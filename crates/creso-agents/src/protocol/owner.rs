//! The agent processes a session owns, so the hub can stop them from any thread.
//!
//! A session thread can be blocked for many seconds while its agent starts or restores a chat
//! (`initialize`, `session/new`, `session/load`) and only reads commands afterwards. Closing the
//! chat or quitting CresoEdit must not wait for that: [`ProcessOwner::stop`] kills the agents
//! right away, on quit together with the helpers in their process groups.

use std::sync::{Arc, Mutex, PoisonError};

use async_channel::{Receiver, Sender};

use super::jsonrpc::{IncomingRpc, JsonRpcProcess, StopScope};
use super::leftover;
use crate::{AgentError, AgentEvent, LocalSessionId};

/// Agent processes started for one hub session; cheap to clone and shared with its threads.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProcessOwner(Arc<Mutex<Owned>>);

#[derive(Debug, Default)]
struct Owned {
    /// Set once the session was closed, with what is killed.
    stopped: Option<StopScope>,
    processes: Vec<JsonRpcProcess>,
    /// Process group of every adopted agent, also of those that ended since: their helpers
    /// stay in the group.
    groups: Vec<u32>,
}

impl ProcessOwner {
    /// Takes ownership of `rpc`, so [`Self::stop`] kills it.
    ///
    /// Returns `false` and kills `rpc` right away when the session already stopped.
    pub(crate) fn adopt(&self, rpc: &JsonRpcProcess) -> bool {
        let mut owned = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(scope) = owned.stopped {
            drop(owned);
            rpc.abort(scope);
            return false;
        }
        owned.processes.retain(JsonRpcProcess::is_running);
        owned.processes.push(rpc.clone());
        // Groups of agents that ended without helpers (such as one-off title helpers) are
        // dropped, so a long session keeps no growing list.
        owned.groups.retain(|&group| leftover::group_exists(group));
        if let Some(group) = rpc.process_group()
            && !owned.groups.contains(&group)
        {
            owned.groups.push(group);
        }
        true
    }

    /// Kills every owned process (and their helpers, depending on `scope`) and each one started
    /// later, without waiting for them.
    ///
    /// Returns the process groups of every agent this session started, where helpers the agents
    /// left behind may still run.
    pub(crate) fn stop(&self, scope: StopScope) -> Vec<u32> {
        let (processes, groups) = {
            let mut owned = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            owned.stopped.get_or_insert(scope);
            (
                std::mem::take(&mut owned.processes),
                std::mem::take(&mut owned.groups),
            )
        };
        for rpc in processes {
            rpc.abort(scope);
        }
        groups
    }
}

/// Starts the session's agent with `spawn` and hands it to `owner`.
///
/// Reports a failed start as [`AgentEvent::Error`] (`what` names the agent) and
/// [`AgentEvent::Exited`]. Returns `None` when it failed or the session was closed meanwhile.
pub(crate) fn launch_owned(
    owner: &ProcessOwner,
    local_id: LocalSessionId,
    event_tx: &Sender<AgentEvent>,
    what: &str,
    spawn: impl FnOnce() -> Result<(JsonRpcProcess, Receiver<IncomingRpc>), AgentError>,
) -> Option<(JsonRpcProcess, Receiver<IncomingRpc>)> {
    match spawn() {
        Ok((rpc, incoming)) => owner.adopt(&rpc).then_some((rpc, incoming)),
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!("Failed to launch {what}: {err}"),
            });
            let _ = event_tx.send_blocking(AgentEvent::Exited {
                local_id,
                exit_code: None,
            });
            None
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::test_support::wait_until_gone;

    fn spawn_sleeper() -> Result<(JsonRpcProcess, u32), Box<dyn std::error::Error>> {
        let (rpc, _incoming) =
            JsonRpcProcess::spawn(Path::new("/bin/sleep"), &["600"], Path::new("/"), &[])?;
        let pid = rpc.pid().ok_or("child missing")?;
        Ok((rpc, pid))
    }

    #[test]
    fn stop_kills_adopted_processes_and_every_later_one() -> Result<(), Box<dyn std::error::Error>>
    {
        let owner = ProcessOwner::default();
        let (first, first_pid) = spawn_sleeper()?;
        assert!(owner.adopt(&first));

        let groups = owner.stop(StopScope::Agent);
        assert_eq!(groups, vec![first_pid], "the agent leads its own group");
        assert!(first.was_aborted());
        assert!(wait_until_gone(first_pid, Duration::from_secs(10)));

        let (late, late_pid) = spawn_sleeper()?;
        assert!(!owner.adopt(&late), "a closed session adopts nothing");
        assert!(late.was_aborted());
        assert!(wait_until_gone(late_pid, Duration::from_secs(10)));
        Ok(())
    }

    #[test]
    fn adopting_forgets_processes_that_already_ended() -> Result<(), Box<dyn std::error::Error>> {
        let owner = ProcessOwner::default();
        let (ended, _) = spawn_sleeper()?;
        assert!(owner.adopt(&ended));
        ended.shutdown();
        let (running, _) = spawn_sleeper()?;
        assert!(owner.adopt(&running));
        let tracked = owner.0.lock().map(|owned| owned.processes.len());
        assert_eq!(tracked.ok(), Some(1));
        let groups = owner.stop(StopScope::AgentAndHelpers);
        assert_eq!(
            groups.len(),
            1,
            "an ended agent without helpers leaves no group"
        );
        Ok(())
    }
}
