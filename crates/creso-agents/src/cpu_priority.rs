//! The CPU priority of agents: slightly lower than CresoEdit's own, so the window and the Remote
//! Companion keep responding while agents build and test with every core.
//!
//! Everything an agent starts inherits its priority. The difference only counts while programs
//! compete for the CPU. On macOS it is the nice value and not the background class, which would
//! keep agents off the performance cores.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

/// Off until the editor applies the user's setting with [`set_lowered`].
static LOWERED: AtomicBool = AtomicBool::new(false);

/// Whether local agents started from now on get a slightly lower priority than this process.
pub fn set_lowered(lowered: bool) {
    LOWERED.store(lowered, Ordering::Relaxed);
}

/// The priority of a new agent process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CpuPriority {
    /// The same as this process.
    Inherited,
    /// Slightly lower than this process.
    Lowered,
}

impl CpuPriority {
    /// The priority the user's setting asks for.
    pub(crate) fn of_agents() -> Self {
        if LOWERED.load(Ordering::Relaxed) {
            Self::Lowered
        } else {
            Self::Inherited
        }
    }

    /// Makes `command` start without a console window and with this priority.
    #[cfg(windows)]
    pub(crate) fn set_creation_flags(self, command: &mut Command) {
        std::os::windows::process::CommandExt::creation_flags(command, self.creation_flags());
    }

    /// Other systems set the priority once the process runs ([`Self::apply_to_group`]).
    #[cfg(not(windows))]
    #[expect(clippy::unused_self, reason = "the priority only matters on Windows")]
    pub(crate) const fn set_creation_flags(self, _command: &mut Command) {}

    /// Windows passes the class on to the programs the agent starts.
    #[cfg(windows)]
    const fn creation_flags(self) -> u32 {
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        let class = match self {
            Self::Inherited => 0,
            Self::Lowered => BELOW_NORMAL_PRIORITY_CLASS,
        };
        creso_core::child_env::CREATE_NO_WINDOW | class
    }

    /// Gives this priority to the process group of an agent that was just started (`leader` is
    /// its process id), with whatever it started meanwhile. When that fails, the agent keeps
    /// the normal priority.
    #[cfg(unix)]
    pub(crate) fn apply_to_group(self, leader: u32) {
        if self == Self::Lowered
            && let Err(err) = lower_group(leader)
            // It already ended, which is reported where its exit is noticed.
            && err != rustix::io::Errno::SRCH
        {
            tracing::warn!(%err, "Could not lower the CPU priority of an agent");
        }
    }
}

/// How much is added to this process's nice value (0 is normal, 19 the lowest priority).
#[cfg(unix)]
const NICE_STEP: i32 = 5;

/// The nice value of an agent started by a process with the nice value `own`.
#[cfg(unix)]
fn lowered_nice(own: i32) -> i32 {
    own.saturating_add(NICE_STEP).min(19)
}

#[cfg(unix)]
fn lower_group(leader: u32) -> rustix::io::Result<()> {
    use rustix::process::{Pid, getpriority_process, setpriority_pgrp};

    let group = i32::try_from(leader)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or(rustix::io::Errno::INVAL)?;
    setpriority_pgrp(Some(group), lowered_nice(getpriority_process(None)?))
}

#[cfg(test)]
mod tests;
