//! What the phone sees of the editor, which may be closed while the chats go on, and news for the
//! program that serves the phones.

use std::sync::atomic::Ordering;

use tokio::sync::watch;

use super::{RemoteBridge, sorted_overviews};
use crate::pilot::PilotStatusDto;
use crate::protocol::ServerEvent;

impl RemoteBridge {
    /// Whether a CresoEdit is open on the computer.
    #[must_use]
    pub fn is_editor_open(&self) -> bool {
        self.inner.editor_open.load(Ordering::Relaxed)
    }

    /// An editor was opened, or the last one was closed. Phones load again what they show, so
    /// they hide what needs an editor.
    pub fn set_editor_open(&self, open: bool) {
        if self.inner.editor_open.swap(open, Ordering::Relaxed) == open {
            return;
        }
        if !open {
            self.close_editor_views();
        }
        self.broadcast_host_settings();
        if self.connected_clients() > 0 {
            let workspaces = match self.inner.workspaces.read() {
                Ok(guard) => sorted_overviews(&guard),
                Err(_) => return,
            };
            self.broadcast(ServerEvent::Resync {
                workspaces,
                chat_deltas: true,
            });
        }
    }

    /// Forgets the Creso Pilot overview of a workspace, which is not open any more.
    pub fn remove_pilot(&self, workspace_id: &str) {
        let pilots = self.inner.pilots.write();
        let removed = pilots.map_or(None, |mut guard| guard.remove(workspace_id));
        if let Some(pilot) = removed {
            self.tell_pilot_closed(workspace_id, pilot);
        }
    }

    fn close_editor_views(&self) {
        let pilots = match self.inner.pilots.write() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(_) => return,
        };
        for (workspace_id, pilot) in pilots {
            self.tell_pilot_closed(&workspace_id, pilot);
        }
        let with_routines: Vec<String> = match self.inner.routines.read() {
            Ok(guard) => guard.keys().cloned().collect(),
            Err(_) => return,
        };
        for workspace_id in with_routines {
            self.sync_routines(&workspace_id, None);
        }
    }

    /// Phones have no word for a Pilot that is gone: it shows as one that cannot be started.
    fn tell_pilot_closed(&self, workspace_id: &str, pilot: PilotStatusDto) {
        if self.connected_clients() > 0 {
            self.broadcast(ServerEvent::PilotUpdated {
                workspace_id: workspace_id.to_owned(),
                pilot: Box::new(pilot.without_editor()),
            });
        }
    }

    /// Changes whenever the server, the connected clients, the paired devices, or the pairing do.
    #[must_use]
    pub fn news(&self) -> watch::Receiver<u64> {
        self.inner.news.subscribe()
    }

    pub(super) fn tell_news(&self) {
        self.inner
            .news
            .send_modify(|number| *number = number.wrapping_add(1));
    }
}
