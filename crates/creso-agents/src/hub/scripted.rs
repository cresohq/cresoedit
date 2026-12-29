//! Agents a test plays itself: no process, no thread, and no network.
//!
//! A hub from [`AgentHub::scripted`] starts its sessions on [`ScriptedAgents`]. The test reads what
//! the app asked for ([`SessionLaunchSpec`], [`SessionCommand`]) and answers with the
//! [`AgentEvent`]s a real CLI would send.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::{Receiver, Sender};

use super::{AgentHub, SessionCommand, SessionLaunchSpec};
use crate::{AgentError, AgentEvent, LocalSessionId};

#[derive(Debug, Default)]
struct Script {
    sessions: BTreeMap<LocalSessionId, (SessionLaunchSpec, Receiver<SessionCommand>)>,
    /// Message the next session fails to start with.
    refusal: Option<String>,
    probes: Vec<LocalSessionId>,
}

/// The agent side of a scripted [`AgentHub`].
#[derive(Debug, Clone)]
pub struct ScriptedAgents {
    script: Arc<Mutex<Script>>,
    events: Sender<AgentEvent>,
}

impl ScriptedAgents {
    fn script<R>(&self, f: impl FnOnce(&mut Script) -> R) -> R {
        f(&mut self.script.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub(super) fn start(
        &self,
        local_id: LocalSessionId,
        spec: SessionLaunchSpec,
        commands: Receiver<SessionCommand>,
    ) -> Result<(), AgentError> {
        self.script(|script| {
            if let Some(message) = script.refusal.take() {
                return Err(std::io::Error::other(message).into());
            }
            script.sessions.insert(local_id, (spec, commands));
            Ok(())
        })
    }

    pub(super) fn note_probe(&self, local_id: LocalSessionId) {
        self.script(|script| script.probes.push(local_id));
    }

    /// Lets the next session fail to start with `message`.
    pub fn refuse_next(&self, message: &str) {
        self.script(|script| script.refusal = Some(message.to_owned()));
    }

    /// IDs of all sessions started so far, oldest first.
    #[must_use]
    pub fn started(&self) -> Vec<LocalSessionId> {
        self.script(|script| script.sessions.keys().copied().collect())
    }

    /// What session `local_id` was started with.
    #[must_use]
    pub fn spec(&self, local_id: LocalSessionId) -> Option<SessionLaunchSpec> {
        self.script(|script| script.sessions.get(&local_id).map(|(spec, _)| spec.clone()))
    }

    /// Sessions whose account quota was asked for without a running CLI.
    #[must_use]
    pub fn probes(&self) -> Vec<LocalSessionId> {
        self.script(|script| script.probes.clone())
    }

    /// Takes the commands session `local_id` got since the last call.
    #[must_use]
    pub fn commands(&self, local_id: LocalSessionId) -> Vec<SessionCommand> {
        self.script(|script| {
            let commands = script.sessions.get(&local_id).map(|(_, commands)| commands);
            commands
                .into_iter()
                .flat_map(|commands| std::iter::from_fn(|| commands.try_recv().ok()))
                .collect()
        })
    }

    /// Sends `event` as the agent it names.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::ProcessExited`] once the hub is gone.
    pub fn send(&self, event: AgentEvent) -> Result<(), AgentError> {
        self.events
            .send_blocking(event)
            .map_err(|_| AgentError::ProcessExited(String::from("the hub")))
    }
}

impl AgentHub {
    /// A hub whose agents a test plays through the returned [`ScriptedAgents`].
    #[must_use]
    pub fn scripted() -> (Self, ScriptedAgents) {
        let mut hub = Self::new();
        let agents = ScriptedAgents {
            script: Arc::default(),
            events: hub.event_tx.clone(),
        };
        hub.scripted = Some(agents.clone());
        (hub, agents)
    }
}
