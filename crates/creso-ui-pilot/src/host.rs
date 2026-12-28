//! Window actions handled by the embedding application.

use std::path::PathBuf;
use std::rc::Rc;

use creso_agents::LocalSessionId;
use creso_kit::{App, Window};

/// Navigation and commands that act on the enclosing window.
#[derive(Debug)]
pub enum WindowAction {
    OpenPilot,
    /// Settings → Creso Pilot.
    OpenPilotSettings,
    OpenFile(PathBuf),
    ShowChat(LocalSessionId),
    InstallGitHubCli,
    SignInToGitHub,
}

type Dispatch = dyn Fn(WindowAction, &mut Window, &mut App);

/// Dispatches an action to the window hosting a Pilot or Routines view.
#[derive(Clone)]
pub struct WindowActions(Rc<Dispatch>);

impl std::fmt::Debug for WindowActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowActions").finish_non_exhaustive()
    }
}

impl WindowActions {
    pub fn new(dispatch: impl Fn(WindowAction, &mut Window, &mut App) + 'static) -> Self {
        Self(Rc::new(dispatch))
    }

    pub(crate) fn dispatch(&self, action: WindowAction, window: &mut Window, cx: &mut App) {
        (self.0)(action, window, cx);
    }
}
