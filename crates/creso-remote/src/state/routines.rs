//! Routines overviews kept by the bridge (only while Routines is on, per workspace).

use crate::protocol::ServerEvent;
use crate::routines::RoutineDto;

use super::RemoteBridge;

impl RemoteBridge {
    /// The workspace's routines, `None` when Routines is off or the workspace sent none.
    #[must_use]
    pub fn routines(&self, workspace_id: &str) -> Option<Vec<RoutineDto>> {
        self.inner.routines.read().ok()?.get(workspace_id).cloned()
    }

    /// Stores a workspace's routines (`None` = Routines is off). When they changed and clients
    /// are connected, sends [`ServerEvent::RoutinesUpdated`].
    pub fn sync_routines(&self, workspace_id: &str, next: Option<Vec<RoutineDto>>) {
        {
            let Ok(mut guard) = self.inner.routines.write() else {
                return;
            };
            if guard.get(workspace_id) == next.as_ref() {
                return;
            }
            match &next {
                Some(routines) => {
                    guard.insert(workspace_id.to_owned(), routines.clone());
                }
                None => {
                    guard.remove(workspace_id);
                }
            }
        }
        if self.connected_clients() == 0 {
            return;
        }
        self.broadcast(ServerEvent::RoutinesUpdated {
            workspace_id: workspace_id.to_owned(),
            routines: next,
        });
    }

    /// Drops every workspace's routines (Routines turned off, or no device can see them).
    pub(super) fn clear_routines(&self) {
        if let Ok(mut guard) = self.inner.routines.write()
            && !guard.is_empty()
        {
            guard.clear();
        }
    }
}
