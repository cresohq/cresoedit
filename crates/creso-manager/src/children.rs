//! Programs the manager starts. They end with it, also when it is killed or crashes.
//!
//! Each one leads a process group (Windows: a job), so what it starts itself ends as well.
//!
//! - The manager ends them before it ends on its own.
//! - On Unix a tiny shell waits next to the manager and ends them once the manager is gone, for
//!   whatever reason. It is started with the first program. On Windows the system does that.
//! - If that shell was killed too, the next manager finds them in a file, with their start time
//!   so that it never ends a program that merely got the same number.

use std::collections::HashMap;
use std::io;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tracing::warn;

use crate::place::Place;

#[cfg(unix)]
#[path = "children/unix.rs"]
mod sys;
#[cfg(windows)]
#[path = "children/windows.rs"]
mod sys;

pub use sys::computer_start;

/// How long ended programs may take to disappear.
const END_LIMIT: Duration = Duration::from_secs(2);

/// Starts programs that end with the manager. Clones share them.
#[derive(Debug, Clone)]
pub struct Children(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    state: Mutex<State>,
    one_ended: Condvar,
}

#[derive(Debug)]
struct State {
    running: HashMap<u32, sys::Tie>,
    keeper: sys::Keeper,
    ended: bool,
}

/// A program the manager started. Dropping this does not end it.
#[derive(Debug)]
pub struct Program {
    /// Its input, if it was piped.
    pub stdin: Option<ChildStdin>,
    /// Its output, if it was piped.
    pub stdout: Option<ChildStdout>,
    /// Its errors, if they were piped.
    pub stderr: Option<ChildStderr>,
    id: u32,
    children: Children,
    exit: Arc<Exit>,
}

#[derive(Debug, Default)]
struct Exit {
    status: Mutex<Option<ExitStatus>>,
    known: Condvar,
}

impl Children {
    /// Ends what an earlier manager in `place` left behind. Only the holder of the manager's
    /// lock may call it.
    pub(crate) fn new(place: &Place) -> Self {
        Self(Arc::new(Inner {
            state: Mutex::new(State {
                running: HashMap::new(),
                keeper: sys::Keeper::new(place.programs()),
                ended: false,
            }),
            one_ended: Condvar::new(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts `command` as the leader of its own group.
    ///
    /// Once it has ended, whatever it left running in its group is ended too.
    ///
    /// # Errors
    /// When it cannot be started, or the manager is ending.
    pub fn spawn(&self, command: &mut Command) -> io::Result<Program> {
        creso_core::child_env::sanitize(command);
        sys::prepare(command);
        let mut state = self.state();
        if state.ended {
            return Err(io::Error::other("the chat manager is ending"));
        }
        state.keeper.get_ready();
        let mut child = command.spawn()?;
        let id = child.id();
        match sys::Tie::new(&mut child) {
            Ok(tie) => state.running.insert(id, tie),
            Err(err) => {
                stop(&mut child);
                return Err(err);
            }
        };
        let State {
            running, keeper, ..
        } = &mut *state;
        keeper.added(id, running);
        drop(state);

        let mut program = Program {
            stdin: child.stdin.take(),
            stdout: child.stdout.take(),
            stderr: child.stderr.take(),
            id,
            children: self.clone(),
            exit: Arc::default(),
        };
        let exit = Arc::clone(&program.exit);
        let children = self.clone();
        let watcher = thread::Builder::new()
            .name(String::from("creso-manager-child"))
            .spawn(move || children.watch(child, &exit));
        if let Err(err) = watcher {
            program.stdin.take();
            program.kill();
            return Err(err);
        }
        Ok(program)
    }

    /// Ends `child` and its group with the manager. For a program whose owner waits for it and
    /// drops the result afterwards; on Unix it has to lead a group of its own.
    ///
    /// # Errors
    /// When that is not possible, or the manager is ending. The caller ends `child` then.
    pub fn tie(&self, child: &mut Child) -> io::Result<Tied> {
        let mut state = self.state();
        if state.ended {
            return Err(io::Error::other("the chat manager is ending"));
        }
        let id = child.id();
        let tie = sys::Tie::new(child)?;
        state.running.insert(id, tie);
        let State {
            running, keeper, ..
        } = &mut *state;
        keeper.added(id, running);
        Ok(Tied {
            id,
            children: self.clone(),
        })
    }

    /// Waits until `child` ends and forgets it.
    fn watch(&self, mut child: Child, exit: &Exit) {
        // Its number stays taken until `wait` below, so nothing else can be hit meanwhile.
        sys::wait_for_end(&mut child);
        {
            let mut state = self.state();
            let State {
                running, keeper, ..
            } = &mut *state;
            if let Some(mut tie) = running.remove(&child.id()) {
                tie.kill();
            }
            keeper.removed(child.id(), running);
        }
        match child.wait() {
            Ok(status) => {
                *exit.status.lock().unwrap_or_else(PoisonError::into_inner) = Some(status);
                exit.known.notify_all();
            }
            Err(err) => warn!(%err, "Could not read how a program of the chat manager ended"),
        }
        self.0.one_ended.notify_all();
    }

    /// Ends all programs and starts no more.
    pub(crate) fn end_all(&self) {
        let mut state = self.state();
        state.ended = true;
        for tie in state.running.values_mut() {
            tie.kill();
        }
        let (mut state, _) = self
            .0
            .one_ended
            .wait_timeout_while(state, END_LIMIT, |state| !state.running.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        if !state.running.is_empty() {
            warn!("Some programs of the chat manager do not end");
        }
        let State {
            running, keeper, ..
        } = &mut *state;
        keeper.finish(running);
    }
}

/// A program that ends with the manager until this is dropped. What it leaves running in its group
/// goes on then.
#[derive(Debug)]
pub struct Tied {
    id: u32,
    children: Children,
}

impl Drop for Tied {
    fn drop(&mut self) {
        {
            let mut state = self.children.state();
            let State {
                running, keeper, ..
            } = &mut *state;
            if let Some(tie) = running.remove(&self.id) {
                tie.let_go();
                keeper.removed(self.id, running);
            }
        }
        self.children.0.one_ended.notify_all();
    }
}

fn stop(child: &mut Child) {
    if let Err(err) = child.kill().and_then(|()| child.wait()) {
        warn!(%err, "Could not end a program of the chat manager");
    }
}

impl Program {
    /// Its process ID.
    #[must_use]
    pub const fn id(&self) -> u32 {
        self.id
    }

    /// Ends the program and everything it started. Does not wait for it.
    pub fn kill(&self) {
        if let Some(tie) = self.children.state().running.get_mut(&self.id) {
            tie.kill();
        }
    }

    /// Blocks until the program has ended.
    #[must_use]
    pub fn wait(&self) -> ExitStatus {
        let mut status = self
            .exit
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(status) = *status {
                return status;
            }
            status = self
                .exit
                .known
                .wait(status)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}
