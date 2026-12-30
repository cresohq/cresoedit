//! Jobs: Windows ends everything in them once the manager no longer holds them.

use std::collections::HashMap;
use std::io;
use std::os::windows::io::AsRawHandle as _;
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Child, Command};

use tracing::warn;
use win32job::{ExtendedLimitInfo, Job};

/// `None`: nothing needs it here.
#[must_use]
pub const fn computer_start() -> Option<String> {
    None
}

pub(super) fn prepare(command: &mut Command) {
    command.creation_flags(creso_core::child_env::CREATE_NO_WINDOW);
}

/// The job of one program. Closing it ends everything in it.
#[derive(Debug)]
pub(super) struct Tie(Option<Job>);

impl Tie {
    pub(super) fn new(child: &mut Child) -> io::Result<Self> {
        let mut limits = ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        let job = Job::create_with_limit_info(&limits).map_err(io::Error::other)?;
        match job.assign_process(child.as_raw_handle().addr().cast_signed()) {
            Ok(()) => Ok(Self(Some(job))),
            // Windows refuses a program that has ended already.
            Err(_) if child.try_wait()?.is_some() => Ok(Self(None)),
            Err(err) => Err(io::Error::other(err)),
        }
    }

    pub(super) fn kill(&mut self) {
        self.0.take();
    }

    /// What still runs in the job goes on.
    pub(super) fn let_go(self) {
        if let Some(job) = &self.0
            && let Err(err) = job.set_extended_limit_info(&ExtendedLimitInfo::new())
        {
            warn!(%err, "Could not let go of the helpers of a program");
        }
    }
}

pub(super) fn wait_for_end(child: &mut Child) {
    if let Err(err) = child.wait() {
        warn!(%err, "Could not wait for a program of the chat manager");
    }
}

/// Nothing to do: the jobs are enough.
#[derive(Debug)]
pub(super) struct Keeper;

#[expect(
    clippy::unused_self,
    clippy::needless_pass_by_ref_mut,
    reason = "the Unix version keeps a guard and a file"
)]
impl Keeper {
    pub(super) fn new(_file: PathBuf) -> Self {
        Self
    }

    pub(super) const fn get_ready(&mut self) {}

    pub(super) const fn added(&mut self, _id: u32, _running: &mut HashMap<u32, Tie>) {}

    pub(super) const fn removed(&mut self, _id: u32, _running: &HashMap<u32, Tie>) {}

    pub(super) const fn finish(&mut self, _running: &HashMap<u32, Tie>) {}
}
