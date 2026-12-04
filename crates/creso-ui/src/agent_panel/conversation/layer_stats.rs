//! Opt-in scroll-layer diagnostics for render measurements.
//!
//! Built with `--features layer-stats`, the timeline logs to the `creso_render` target once a
//! second while it renders (on every scroll frame):
//!
//! - gpui-fast's layer counters: frames that composited a layer, painted one again, or demoted
//!   one;
//! - how often each entity and global the timeline and its rows read changed. gpui-fast treats
//!   every notify of an entity they read, and every `update_global`/`global_mut` of a global they
//!   read (even one that leaves it as it was), as a change, and renders the rows again for it.
//!
//! Without the feature, [`Probe`] is empty and [`sample`] does nothing.

#[cfg(not(feature = "layer-stats"))]
use gpui_kit::{Context, WeakEntity, Window};

#[cfg(not(feature = "layer-stats"))]
use crate::agent_panel::AgentPanelView;
#[cfg(not(feature = "layer-stats"))]
use crate::agent_panel::conversation::TimelineView;

#[cfg(feature = "layer-stats")]
pub(super) use enabled::{Probe, sample};

#[cfg(feature = "layer-stats")]
mod enabled {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gpui_kit::{Context, Subscription, WeakEntity, Window};

    use crate::agent_panel::AgentPanelView;
    use crate::agent_panel::conversation::TimelineView;

    type Counts = Rc<RefCell<BTreeMap<&'static str, u64>>>;

    /// Change counters for what the timeline reads, set up on its first render.
    pub(in crate::agent_panel) struct Probe {
        last: Option<Instant>,
        counts: Option<Counts>,
        subscriptions: Vec<Subscription>,
    }

    impl Probe {
        pub(in crate::agent_panel) const fn new() -> Self {
            Self {
                last: None,
                counts: None,
                subscriptions: Vec::new(),
            }
        }

        fn watch(
            &mut self,
            panel: &WeakEntity<AgentPanelView>,
            cx: &mut Context<'_, TimelineView>,
        ) {
            fn bump(counts: &Counts, name: &'static str) {
                *counts.borrow_mut().entry(name).or_default() += 1;
            }
            let all = Counts::default();
            self.counts = Some(all.clone());
            macro_rules! global {
                ($name:literal, $ty:ty) => {{
                    let counts = all.clone();
                    self.subscriptions
                        .push(cx.observe_global::<$ty>(move |_, _| bump(&counts, $name)));
                }};
            }
            global!("AgentRegistry", crate::agent_registry::AgentRegistry);
            global!("AppState", crate::app_state::AppState);
            global!("SharedAgentProfiles", crate::app_state::SharedAgentProfiles);
            global!("SharedCliState", crate::agent_registry::SharedCliState);
            global!("TtsPlayer", crate::tts_player::TtsPlayer);
            global!("SpeechModels", crate::speech_models::SpeechModels);
            global!("ComponentTheme", gpui_kit::component::Theme);
            global!("BaseTheme", gpui_kit::base::Theme);
            global!("GlobalState", gpui_kit::base::GlobalState);
            global!("TextViewDefaults", gpui_kit::base::TextViewDefaults);

            let Some(panel) = panel.upgrade() else {
                return;
            };
            let (workspace, prompt_input) = {
                let panel = panel.read(cx);
                (panel.workspace.upgrade(), panel.state.prompt_input.clone())
            };
            let counts = all.clone();
            self.subscriptions
                .push(cx.observe(&panel, move |_, _, _| bump(&counts, "panel")));
            let counts = all.clone();
            self.subscriptions
                .push(cx.observe(&prompt_input, move |_, _, _| bump(&counts, "prompt_input")));
            if let Some(workspace) = workspace {
                let counts = all.clone();
                self.subscriptions
                    .push(cx.observe(&workspace, move |_, _, _| bump(&counts, "workspace")));
            }
        }
    }

    /// Logs and resets the counters if a second has passed since the last sample.
    pub(in crate::agent_panel) fn sample(
        probe: &mut Probe,
        panel: &WeakEntity<AgentPanelView>,
        window: &mut Window,
        cx: &mut Context<'_, TimelineView>,
    ) {
        let now = Instant::now();
        let Some(last) = probe.last else {
            probe.watch(panel, cx);
            probe.last = Some(now);
            window.reset_layout_stats();
            return;
        };
        if now.duration_since(last) < Duration::from_secs(1) {
            return;
        }
        probe.last = Some(now);
        let stats = window.layout_stats();
        window.reset_layout_stats();
        let changes = probe
            .counts
            .as_ref()
            .map_or_default(|counts| std::mem::take(&mut *counts.borrow_mut()));
        let changes: Vec<String> = changes
            .into_iter()
            .map(|(name, count)| format!("{name}={count}"))
            .collect();
        tracing::info!(
            target: "creso_render",
            frames = stats.frames,
            composited = stats.layer_frames_composited,
            repainted = stats.layer_frames_repainted,
            demoted = stats.layers_demoted,
            input_rebuilds = stats.layer_rebuilds_for_input,
            views_built = stats.views_built,
            views_reused = stats.views_reused,
            changes = %changes.join(" "),
            "scroll layers"
        );
    }
}

/// Without `layer-stats`, nothing is watched.
#[cfg(not(feature = "layer-stats"))]
pub(super) struct Probe;

#[cfg(not(feature = "layer-stats"))]
impl Probe {
    pub(super) const fn new() -> Self {
        Self
    }
}

/// Without `layer-stats`, sampling does nothing.
#[cfg(not(feature = "layer-stats"))]
pub(super) const fn sample(
    _probe: &mut Probe,
    _panel: &WeakEntity<AgentPanelView>,
    _window: &mut Window,
    _cx: &mut Context<'_, TimelineView>,
) {
}
