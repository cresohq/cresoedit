//! Render-isolated GPUI view entity for the Agent Dock and Fullscreen AI Workspace.
//!
//! Streaming token updates and the 1-second elapsed timer notify only [`AgentPanelSurface`]
//! whenever workspace-wide status-bar badge counts are unchanged, keeping the code editor,
//! file tree, tab bar, and Git panel out of the repaint hot path.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Render, Subscription, WeakEntity, Window, div,
};

use crate::workspace::CresoWorkspace;

/// Which agent layout surface an [`AgentPanelSurface`] renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentSurfaceMode {
    Dock,
    Fullscreen,
}

/// Independent GPUI view entity wrapping either the side Agent Dock or Fullscreen Agent view.
pub(crate) struct AgentPanelSurface {
    workspace: WeakEntity<CresoWorkspace>,
    mode: AgentSurfaceMode,
    /// `is_fullscreen` for [`AgentSurfaceMode::Dock`]; `reserve_traffic_lights` for [`AgentSurfaceMode::Fullscreen`].
    layout_flag: Arc<AtomicBool>,
    _workspace_observe: Subscription,
}

impl AgentPanelSurface {
    /// Creates a new render-isolated agent surface observing workspace-level redraws.
    pub(crate) fn new(
        workspace: &Entity<CresoWorkspace>,
        mode: AgentSurfaceMode,
        layout_flag: Arc<AtomicBool>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let weak = workspace.downgrade();
        let workspace_observe = cx.observe(workspace, |_, _, cx| cx.notify());
        Self {
            workspace: weak,
            mode,
            layout_flag,
            _workspace_observe: workspace_observe,
        }
    }
}

impl Render for AgentPanelSurface {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(ws) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        let mode = self.mode;
        let layout_flag = self.layout_flag.load(Ordering::Relaxed);
        // Updating the parent entity without calling `ws_cx.notify()` borrows its state
        // cleanly for rendering while keeping `CresoWorkspace` clean (no full-window repaint).
        ws.update(cx, |this, ws_cx| {
            this.ensure_agent_ui_entries(ws_cx);
            match mode {
                AgentSurfaceMode::Dock => this
                    .render_agent_dock(layout_flag, ws_cx)
                    .into_any_element(),
                AgentSurfaceMode::Fullscreen => this
                    .render_agent_fullscreen_view(layout_flag, ws_cx)
                    .into_any_element(),
            }
        })
    }
}

/// Decides whether an agent update requires a full [`CresoWorkspace`] notification (e.g. to
/// update status-bar working/approval badges) or can repaint only the active [`AgentPanelSurface`].
#[must_use]
pub(crate) const fn should_notify_workspace_for_agent_update(
    prev_counts: (usize, usize),
    next_counts: (usize, usize),
    force_workspace: bool,
) -> bool {
    force_workspace || prev_counts.0 != next_counts.0 || prev_counts.1 != next_counts.1
}

/// Paired Dock and Fullscreen render-isolated agent surfaces + their lock-free layout flags.
pub(crate) struct AgentSurfaces {
    pub(crate) dock: Entity<AgentPanelSurface>,
    pub(crate) fullscreen: Entity<AgentPanelSurface>,
    dock_is_fullscreen: Arc<AtomicBool>,
    fullscreen_reserve_traffic_lights: Arc<AtomicBool>,
}

/// Creates both the Dock and Fullscreen isolated surfaces for a [`CresoWorkspace`].
pub(crate) fn create_agent_surfaces(cx: &mut Context<'_, CresoWorkspace>) -> AgentSurfaces {
    let ws = cx.entity();
    let dock_is_fullscreen = Arc::new(AtomicBool::new(false));
    let fullscreen_reserve_traffic_lights = Arc::new(AtomicBool::new(false));
    let dock_flag = Arc::clone(&dock_is_fullscreen);
    let fs_flag = Arc::clone(&fullscreen_reserve_traffic_lights);
    let dock = cx.new(|cx| AgentPanelSurface::new(&ws, AgentSurfaceMode::Dock, dock_flag, cx));
    let fullscreen =
        cx.new(|cx| AgentPanelSurface::new(&ws, AgentSurfaceMode::Fullscreen, fs_flag, cx));
    AgentSurfaces {
        dock,
        fullscreen,
        dock_is_fullscreen,
        fullscreen_reserve_traffic_lights,
    }
}

impl CresoWorkspace {
    /// Syncs layout flags and returns the render-isolated side Agent Dock entity.
    pub(crate) fn mount_agent_dock(&self, is_fullscreen: bool) -> Entity<AgentPanelSurface> {
        self.agents
            .surfaces
            .dock_is_fullscreen
            .store(is_fullscreen, Ordering::Relaxed);
        self.agents.surfaces.dock.clone()
    }

    /// Syncs layout flags and returns the render-isolated Fullscreen AI Workspace entity.
    pub(crate) fn mount_agent_fullscreen(
        &self,
        reserve_traffic_lights: bool,
    ) -> Entity<AgentPanelSurface> {
        self.agents
            .surfaces
            .fullscreen_reserve_traffic_lights
            .store(reserve_traffic_lights, Ordering::Relaxed);
        self.agents.surfaces.fullscreen.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::should_notify_workspace_for_agent_update;

    #[test]
    fn unchanged_status_counts_keep_repaints_isolated_to_agent_surface() {
        assert!(!should_notify_workspace_for_agent_update(
            (1, 0),
            (1, 0),
            false
        ));
        assert!(should_notify_workspace_for_agent_update(
            (1, 0),
            (0, 0),
            false
        ));
        assert!(should_notify_workspace_for_agent_update(
            (1, 0),
            (1, 1),
            false
        ));
        assert!(should_notify_workspace_for_agent_update(
            (1, 0),
            (1, 0),
            true
        ));
    }
}
