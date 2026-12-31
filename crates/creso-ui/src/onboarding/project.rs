//! Project step of the first-run setup wizard: discovers existing projects from Claude Code,
//! Codex, and Antigravity in the background while keeping manual folder selection working as before.

use std::collections::BTreeSet;
use std::path::PathBuf;

use creso_chats_client::protocol::{Answer, Command, ExternalProject, ImportCommand};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::checkbox::Checkbox;
use creso_kit::component::{ActiveTheme as _, Sizable as _};
use creso_kit::{
    Context, Div, FontWeight, InteractiveElement, ParentElement as _, ScrollHandle,
    StatefulInteractiveElement, Styled as _, Window, div, px, rems,
};
use creso_ui_agents::chats;

use crate::actions::shortcut_text;
use crate::home_path::compact_home_path;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DiscoveryStatus {
    #[default]
    Idle,
    Loading,
    Loaded,
    Failed,
}

/// Interactive state held for the Project step while the setup wizard is open.
#[derive(Default)]
pub(crate) struct ProjectStepState {
    status: DiscoveryStatus,
    /// Discovered local projects, ordered most recently used first.
    pub(crate) discovered: Vec<ExternalProject>,
    /// Selected discovered project paths (all selected by default).
    pub(crate) selected: BTreeSet<PathBuf>,
    pub(crate) scroll: ScrollHandle,
}

impl ProjectStepState {
    /// Returns the selected project paths in their discovery order (most recently used first).
    #[must_use]
    pub(crate) fn selected_in_order(&self) -> Vec<PathBuf> {
        self.discovered
            .iter()
            .filter(|project| self.selected.contains(&project.path))
            .map(|project| project.path.clone())
            .collect()
    }

    fn toggle_project(&mut self, path: &PathBuf) {
        if !self.selected.remove(path) {
            self.selected.insert(path.clone());
        }
    }

    fn toggle_all(&mut self) {
        let all_selected = self
            .discovered
            .iter()
            .all(|project| self.selected.contains(&project.path));
        if all_selected {
            self.selected.clear();
        } else {
            self.selected = self
                .discovered
                .iter()
                .map(|project| project.path.clone())
                .collect();
        }
    }
}

/// Starts background project discovery once when entering the Project step.
pub(super) fn enter_step(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let should_start = matches!(
        &ws.modal.active,
        Some(ActiveModal::Onboarding(state)) if state.project.status == DiscoveryStatus::Idle
    );
    if !should_start {
        return;
    }
    if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
        state.project.status = DiscoveryStatus::Loading;
    }

    cx.spawn_in(window, async move |this, cx| {
        let Ok(rx) =
            cx.update(|_, cx| chats::answer(Command::Import(ImportCommand::DiscoverProjects), cx))
        else {
            return;
        };
        let discovered = match rx.recv().await {
            Ok(Ok(Answer::ExternalProjects(projects))) => Some(projects),
            error => {
                tracing::warn!(?error, "Project discovery failed");
                None
            }
        };
        let _ = this.update(cx, |ws, cx| {
            if let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active {
                let Some(discovered) = discovered else {
                    state.project.status = DiscoveryStatus::Failed;
                    cx.notify();
                    return;
                };
                // Only pre-select discovered projects if the user is still on the Project step of
                // first-run setup; if they already skipped past it (or are re-running setup), do
                // not silently select projects behind their back.
                if state.step == super::OnboardingStep::Project && !state.is_rerun {
                    state.project.selected = discovered.iter().map(|p| p.path.clone()).collect();
                }
                state.project.discovered = discovered;
                state.project.status = DiscoveryStatus::Loaded;
                cx.notify();
            }
        });
    })
    .detach();
}

/// Renders the Project step body. Without any found projects, it looks identical to before.
pub(super) fn render_step(
    ws: &CresoWorkspace,
    state: &ProjectStepState,
    prefilled_name: Option<&str>,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let current_project = ws
        .explorer
        .root_path()
        .and_then(|path| path.file_name().and_then(|name| name.to_str()))
        .or(prefilled_name);
    let button_label = if current_project.is_some() {
        tr!("onboarding.onboarding.open_another_folder")
    } else {
        tr!("onboarding.onboarding.open_project_folder")
    };

    let mut content = div()
        .flex()
        .flex_col()
        .gap_3()
        .py_2()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(tr!("onboarding.onboarding.open_a_project")),
        )
        .child(
            div()
                .text_sm()
                .text_color(muted)
                .child(shortcut_text(tr_template!(
                    "onboarding.onboarding.choose_a_folder_to_start_editing"
                ))),
        )
        .children(current_project.map(|name| {
            div()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary.opacity(0.45))
                .text_xs()
                .text_color(theme.foreground)
                .child(tr!("onboarding.onboarding.current_project", name))
        }));

    match state.status {
        DiscoveryStatus::Loading => content = content.child(tr!("app.import_chats.searching")),
        DiscoveryStatus::Failed => {
            content = content.child(tr!("app.import_chats.discovery_failed"));
        }
        _ => {}
    }
    if !state.discovered.is_empty() {
        content = content.child(render_discovered_list(state, cx));
    }

    content.child(
        div()
            .id("onboarding-open-folder")
            .px_4()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .bg(if state.discovered.is_empty() {
                theme.primary
            } else {
                theme.secondary
            })
            .text_sm()
            .text_color(if state.discovered.is_empty() {
                theme.primary_foreground
            } else {
                theme.secondary_foreground
            })
            .on_click(cx.listener(|_this, _, window, cx| {
                CresoWorkspace::open_folder_dialog(window, cx);
            }))
            .child(button_label),
    )
}

fn render_discovered_list(state: &ProjectStepState, cx: &Context<'_, CresoWorkspace>) -> Div {
    let muted = cx.theme().muted_foreground;
    let all_selected = state
        .discovered
        .iter()
        .all(|project| state.selected.contains(&project.path));

    let mut list = div()
        .id("onboarding-discovered-projects")
        .track_scroll(&state.scroll)
        .overflow_y_scroll()
        .max_h(rems(13.0))
        .flex()
        .flex_col()
        .gap_1();

    for (index, project) in state.discovered.iter().enumerate() {
        let checked = state.selected.contains(&project.path);
        list = list.child(render_discovered_project_row(index, project, checked, cx));
    }

    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(tr!("onboarding.project.found_heading")),
                )
                .child(
                    Button::new("onboarding-projects-toggle-all")
                        .xsmall()
                        .ghost()
                        .label(if all_selected {
                            tr!("onboarding.project.deselect_all")
                        } else {
                            tr!("onboarding.project.select_all")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(ActiveModal::Onboarding(state)) = &mut this.modal.active {
                                state.project.toggle_all();
                                cx.notify();
                            }
                        })),
                ),
        )
        .child(list)
}

fn render_discovered_project_row(
    index: usize,
    project: &ExternalProject,
    checked: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl creso_kit::IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let path_row = project.path.clone();
    let path_cb = project.path.clone();
    let tools: Vec<&str> = project.tools.iter().map(|t| t.display_name()).collect();
    let meta = format!(
        "{} · {}",
        tools.join(tr!("common.list_separator")),
        tr_n!("onboarding.project.chats_count", project.chat_count)
    );

    div()
        .id(("onboarding-project-row", index))
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().secondary.opacity(0.5)))
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(ActiveModal::Onboarding(state)) = &mut this.modal.active {
                state.project.toggle_project(&path_row);
                cx.notify();
            }
        }))
        .child(
            Checkbox::new(("onboarding-project-cb", index))
                .checked(checked)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(ActiveModal::Onboarding(state)) = &mut this.modal.active {
                        state.project.toggle_project(&path_cb);
                        cx.notify();
                    }
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .truncate()
                        .child(project.name.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(compact_home_path(&project.path)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_xs()
                .text_color(muted)
                .child(meta),
        )
}
