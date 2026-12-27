//! Ties the voice to this process: Windows ends it when this process ends for whatever reason.

use std::io;
use std::os::windows::io::AsRawHandle as _;
use std::process::Child;

use tracing::warn;
use win32job::{ExtendedLimitInfo, Job, PriorityClass};

/// Ends `child` once the returned job is dropped or this process is gone.
///
/// The job also puts the voice ahead of other programs. It works on half of the processor's
/// threads, which wait for each other after every small step: when a build keeps all of them busy,
/// Windows otherwise lets the voice wait so often that it needs many seconds for a word.
pub(super) fn end_with_this_process(child: &Child) -> io::Result<Job> {
    let mut limits = ExtendedLimitInfo::new();
    limits.limit_kill_on_job_close();
    let job = Job::create_with_limit_info(&limits)?;
    job.assign_process(child.as_raw_handle().addr().cast_signed())?;
    // On its own, so that a refused priority does not keep the voice alive.
    limits.limit_priority_class(PriorityClass::AboveNormal);
    if let Err(err) = job.set_extended_limit_info(&limits) {
        warn!(%err, "Could not raise the priority of the voice");
    }
    Ok(job)
}

#[cfg(test)]
mod tests;
