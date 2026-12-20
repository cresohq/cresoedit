//! First-run and re-runnable setup wizard:
//! welcome → shortcut style (Linux) → theme → agents → git identity → extensions → project →
//! good to know.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative, rems,
};

mod agents;
mod exit;
mod extensions;
mod git_identity;
mod good_to_know;
mod prefill;
mod shortcut_style;
mod steps;
mod terminal_command;

pub(crate) use exit::CloseRequest as OnboardingCloseRequest;
pub(crate) use shortcut_style::style_after as shortcut_style_after;
pub(crate) use steps::OnboardingStep;

use crate::actions::shortcut_text;
use crate::app_state;
use crate::modals::ActiveModal;
use crate::theme::Scheme;
use crate::workspace::CresoWorkspace;

/// Public GitHub repository URL used by the "Good to know" star CTA.
pub(crate) const ONBOARDING_GITHUB_URL: &str = "https://github.com/cresohq/cresoedit";

/// Line under the welcome title.
const WELCOME_TAGLINE: &str = if cfg!(target_os = "macos") {
    "Native Mac editing. Your choice of coding agent."
} else if cfg!(windows) {
    "Native Windows editing. Your choice of coding agent."
} else {
    "Native Linux editing. Your choice of coding agent."
};

/// Interactive state for the open setup wizard modal.
#[expect(
    clippy::struct_excessive_bools,
    reason = "wizard tracks independent setup checkboxes and first-run/init flags"
)]
pub(crate) struct OnboardingState {
    pub(crate) step: OnboardingStep,
    pub(crate) theme_scroll: ScrollHandle,
    pub(crate) agents_scroll: ScrollHandle,
    /// Whether the Agents step already narrowed the enabled agents to the initial selection.
    pub(crate) agents_initialized: bool,
    pub(crate) focus_handle: FocusHandle,
    /// macOS: install the `cresoedit` command when the wizard is finished.
    pub(crate) install_command: bool,
    /// Enable the built-in read-only CresoEdit MCP server when the wizard is finished.
    pub(crate) enable_cresoedit_mcp: bool,
    /// Let agents propose changes to CresoEdit when the wizard is finished (needs the server).
    pub(crate) enable_agent_setup: bool,
    /// Whether the wizard was opened manually by an existing user (**Help → Run Setup Again**).
    pub(crate) is_rerun: bool,
    /// Display name of the already-open project folder when re-running setup.
    pub(crate) open_project_name: Option<String>,
    pub(crate) git_identity: git_identity::GitIdentityStepState,
    pub(crate) extensions: extensions::ExtensionsStepState,
}

impl OnboardingState {
    fn new(
        install_command: bool,
        (enable_cresoedit_mcp, enable_agent_setup): (bool, bool),
        is_rerun: bool,
        open_project_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            step: OnboardingStep::Welcome,
            theme_scroll: ScrollHandle::new(),
            agents_scroll: ScrollHandle::new(),
            agents_initialized: false,
            focus_handle,
            install_command,
            enable_cresoedit_mcp,
            enable_agent_setup,
            is_rerun,
            open_project_name,
            git_identity: git_identity::GitIdentityStepState::new(window, cx),
            extensions: extensions::ExtensionsStepState::default(),
        }
    }
}

/// Called by the extension store once the online catalog finishes loading.
pub(crate) fn on_addon_catalog_loaded(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if matches!(
        &ws.modal.active,
        Some(ActiveModal::Onboarding(state)) if state.step == OnboardingStep::Extensions
    ) {
        extensions::probe_missing_sizes_if_ready(ws, window, cx);
    }
}

impl CresoWorkspace {
    pub(crate) fn initial_onboarding_modal(
        completed: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<ActiveModal> {
        exit::shows_on_start(completed).then(|| {
            ActiveModal::Onboarding(Box::new(OnboardingState::new(
                cfg!(target_os = "macos"),
                (true, false),
                false,
                None,
                window,
                cx,
            )))
        })
    }

    /// Opens the setup wizard for an existing user (**Help → Run Setup Again** or command
    /// palette). Existing choices are prefilled and nothing is uninstalled or deleted.
    pub(crate) fn open_onboarding_wizard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.focus_onboarding_if_open(window, cx) {
            return;
        }
        self.cancel_theme_preview(window, cx);
        let prefill = prefill::OnboardingPrefill::from_state(
            &self.config,
            &self.agent_state(cx).profiles,
            crate::workspace::extensions::addon_store::installed_addon_ids(self),
            self.explorer.root_path(),
            true,
            cfg!(target_os = "macos"),
        );
        self.modal.active = Some(ActiveModal::Onboarding(Box::new(OnboardingState::new(
            prefill.install_shell_command,
            (prefill.enable_cresoedit_mcp, prefill.enable_agent_setup),
            prefill.is_rerun,
            prefill.open_project_name,
            window,
            cx,
        ))));
        cx.notify();
    }

    /// Focuses the onboarding card when the wizard is open. Returns `true` if focus was claimed.
    pub(crate) fn focus_onboarding_if_open(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(ActiveModal::Onboarding(state)) = &self.modal.active else {
            return false;
        };
        state.focus_handle.focus(window, cx);
        true
    }

    pub(crate) fn advance_onboarding(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::Onboarding(state)) = &self.modal.active else {
            return;
        };
        match state.step.next() {
            Some(next) => self.go_to_onboarding_step(next, window, cx),
            None => self.close_onboarding(exit::CloseRequest::Finish, window, cx),
        }
    }

    pub(crate) fn retreat_onboarding(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::Onboarding(state)) = &self.modal.active else {
            return;
        };
        if let Some(prev) = state.step.previous() {
            self.go_to_onboarding_step(prev, window, cx);
        }
    }

    fn go_to_onboarding_step(
        &mut self,
        target: OnboardingStep,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(ActiveModal::Onboarding(state)) = &mut self.modal.active {
            state.step = target;
            state.focus_handle.focus(window, cx);
        } else {
            return;
        }
        self.enter_onboarding_step(target, window, cx);
        cx.notify();
    }

    fn enter_onboarding_step(
        &mut self,
        step: OnboardingStep,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        match step {
            OnboardingStep::Theme => {
                let choices = app_state::themes(cx).matching("");
                if let Some(index) = choices
                    .iter()
                    .position(|(id, _)| id.as_str() == self.config.theme_id.as_str())
                    && let Some(ActiveModal::Onboarding(state)) = &mut self.modal.active
                {
                    state.theme_scroll.scroll_to_item(index);
                }
            }
            OnboardingStep::Agents => agents::enter_step(self, cx),
            OnboardingStep::GitIdentity => git_identity::enter_step(self, window, cx),
            OnboardingStep::Extensions => extensions::enter_step(self, window, cx),
            OnboardingStep::Welcome
            | OnboardingStep::Shortcuts
            | OnboardingStep::Project
            | OnboardingStep::GoodToKnow => {}
        }
    }

    /// Ends the wizard when `request` is one that ends it ([`exit::CloseRequest`]) and saves
    /// that it is done. Other requests leave it open on the same step.
    pub(crate) fn close_onboarding(
        &mut self,
        request: exit::CloseRequest,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !request.ends_onboarding() {
            return;
        }
        let (
            was_open,
            install_command,
            (enable_cresoedit_mcp, enable_agent_setup),
            selected_extensions,
        ) = match &self.modal.active {
            Some(ActiveModal::Onboarding(state)) => (
                true,
                state.install_command,
                (state.enable_cresoedit_mcp, state.enable_agent_setup),
                state.extensions.selected.clone(),
            ),
            _ => (
                false,
                false,
                (false, false),
                std::collections::BTreeSet::new(),
            ),
        };
        if exit::installs_command(request, install_command) {
            crate::shell_command::install(cx);
        }
        if was_open && exit::applies_cresoedit_mcp(request) {
            self.config.cresoedit_mcp_server = enable_cresoedit_mcp;
            self.config.agent_setup_changes = enable_cresoedit_mcp && enable_agent_setup;
        }
        let releases_to_install =
            if exit::installs_extensions(request, !selected_extensions.is_empty()) {
                crate::workspace::extensions::addon_store::addon_catalog(self).map_or_default(
                    |catalog| {
                        let installed =
                            crate::workspace::extensions::addon_store::installed_addon_ids(self);
                        extensions::selected_releases_to_install(
                            catalog.releases(),
                            &selected_extensions,
                            &installed,
                        )
                    },
                )
            } else {
                Vec::new()
            };
        self.config.onboarding_completed = true;
        if was_open {
            self.modal.active = None;
            self.focus_active_editor(window, cx);
        }
        self.persist_config_async(cx);
        if !releases_to_install.is_empty() {
            crate::workspace::extensions::addon_store::queue_onboarding_extension_installs(
                self,
                releases_to_install,
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// After a project folder is opened during the Project step, move to Good to know.
    pub(crate) fn advance_onboarding_after_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(
            &self.modal.active,
            Some(ActiveModal::Onboarding(state)) if state.step == OnboardingStep::Project
        ) {
            self.advance_onboarding(window, cx);
        }
    }

    /// Moves theme selection with ↑/↓ during the onboarding Theme step (live preview).
    pub(crate) fn move_onboarding_theme_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let is_theme_step = matches!(
            &self.modal.active,
            Some(ActiveModal::Onboarding(state)) if state.step == OnboardingStep::Theme
        );
        if !is_theme_step {
            return;
        }

        let choices = app_state::themes(cx).matching("");
        if choices.is_empty() {
            return;
        }
        let current = choices
            .iter()
            .position(|(id, _)| id.as_str() == self.config.theme_id.as_str())
            .unwrap_or(0);
        let index = if delta == 0 {
            current
        } else {
            current
                .saturating_add_signed(delta)
                .min(choices.len().saturating_sub(1))
        };
        let Some(id) = choices.get(index).map(|(id, _)| (*id).clone()) else {
            return;
        };

        if let Some(ActiveModal::Onboarding(state)) = &mut self.modal.active {
            state.theme_scroll.scroll_to_item(index);
        }
        self.commit_theme(id, window, cx);
        cx.notify();
    }

    pub(crate) fn render_onboarding_modal(&self, cx: &Context<'_, Self>) -> AnyElement {
        let Some(ActiveModal::Onboarding(state)) = &self.modal.active else {
            return div().into_any_element();
        };

        let theme = cx.theme();
        let step = state.step;
        let body = match step {
            OnboardingStep::Welcome => self.render_onboarding_welcome(cx).into_any_element(),
            OnboardingStep::Shortcuts => {
                shortcut_style::render_step(self.config.shortcut_style, cx).into_any_element()
            }
            OnboardingStep::Theme => self
                .render_onboarding_theme(&state.theme_scroll, cx)
                .into_any_element(),
            OnboardingStep::Agents => agents::render_step(
                self,
                &state.agents_scroll,
                (state.enable_cresoedit_mcp, state.enable_agent_setup),
                cx,
            )
            .into_any_element(),
            OnboardingStep::GitIdentity => {
                git_identity::render_step(self, &state.git_identity, cx).into_any_element()
            }
            OnboardingStep::Extensions => {
                extensions::render_step(self, &state.extensions, cx).into_any_element()
            }
            OnboardingStep::Project => self
                .render_onboarding_project(state.open_project_name.as_deref(), cx)
                .into_any_element(),
            OnboardingStep::GoodToKnow => {
                good_to_know::render_step(state.install_command, state.enable_cresoedit_mcp, cx)
                    .into_any_element()
            }
        };

        let use_list_keys = matches!(step, OnboardingStep::Theme | OnboardingStep::Shortcuts);

        div()
            .id("onboarding-card")
            .track_focus(&state.focus_handle)
            .when(use_list_keys, |card| {
                card.key_context(crate::actions::MODAL_LIST_CONTEXT)
            })
            .w(rems(38.))
            .max_w(relative(0.92))
            .max_h(relative(0.9))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus_onboarding_if_open(window, cx);
                cx.stop_propagation();
            }))
            .child(Self::render_onboarding_header(step, cx))
            .child(body)
            .child(self.render_onboarding_footer(state, cx))
            .into_any_element()
    }

    fn render_onboarding_header(step: OnboardingStep, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(div().text_xs().text_color(muted).child(format!(
                "Step {} of {}",
                step.number(),
                steps::step_count()
            )))
            .child(
                div()
                    .id("onboarding-skip")
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(muted)
                    .hover(|s| s.text_color(cx.theme().foreground))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_onboarding(exit::CloseRequest::Skip, window, cx);
                    }))
                    .child("Skip"),
            )
    }

    fn render_onboarding_welcome(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .py_4()
            .children(self.app_icon_image(rems(4.5)))
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(format!("Welcome to {}", self.metadata.name())),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .text_center()
                    .child(WELCOME_TAGLINE),
            )
    }

    fn render_onboarding_theme(&self, scroll: &ScrollHandle, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let catalog = app_state::themes(cx);
        let choices = catalog.matching("");
        let selected = self.config.theme_id.as_str();

        let mut list = div()
            .id("onboarding-theme-list")
            .track_scroll(scroll)
            .overflow_y_scroll()
            .max_h(rems(16.))
            .flex()
            .flex_col()
            .gap_1();

        for (i, (id, entry)) in choices.into_iter().enumerate() {
            list = list.child(Self::onboarding_theme_row(i, id, entry, selected, cx));
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Pick a color theme"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(shortcut_text(
                        "↑ ↓ to preview · click to select · change anytime later with {open_theme_picker}.",
                    )),
            )
            .child(list)
    }

    fn onboarding_theme_row(
        index: usize,
        id: &str,
        entry: &Scheme,
        selected: &str,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let chosen = id.to_owned();
        let is_selected = id == selected;
        let bg = if is_selected {
            theme.sidebar_accent
        } else {
            theme.popover
        };
        let swatches = entry
            .swatches
            .into_iter()
            .fold(div().flex().gap_0p5(), |row: Div, color| {
                row.child(div().size(px(12.)).rounded_sm().bg(color))
            });

        div()
            .id(("onboarding-theme", index))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(bg)
            .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.commit_theme(chosen.clone(), window, cx);
                cx.notify();
            }))
            .child(swatches)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_sm()
                    .child(entry.config.name.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .rounded_sm()
                    .px_1()
                    .bg(theme.secondary)
                    .text_color(theme.secondary_foreground)
                    .child(entry.category.label()),
            )
    }

    fn render_onboarding_project(
        &self,
        prefilled_name: Option<&str>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let current_project = self
            .explorer
            .root_path()
            .and_then(|path| path.file_name().and_then(|name| name.to_str()))
            .or(prefilled_name);
        let button_label = if current_project.is_some() {
            "Open Another Folder…"
        } else {
            "Open Project Folder"
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .py_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Open a project"),
            )
            .child(div().text_sm().text_color(theme.muted_foreground).child(shortcut_text(
                "Choose a folder to start editing. You can open another project anytime with {open_folder}.",
            )))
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
                    .child(format!("Current project: {name}"))
            }))
            .child(
                div()
                    .id("onboarding-open-folder")
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(theme.primary)
                    .text_sm()
                    .text_color(theme.primary_foreground)
                    .on_click(cx.listener(|_this, _, window, cx| {
                        Self::open_folder_dialog(window, cx);
                    }))
                    .child(button_label),
            )
    }

    fn render_onboarding_footer(
        &self,
        state: &OnboardingState,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let step = state.step;
        let has_project = self.explorer.root_path().is_some() || state.open_project_name.is_some();
        let primary_label = match step {
            OnboardingStep::GoodToKnow => {
                if state.is_rerun {
                    "Done"
                } else {
                    "Get started"
                }
            }
            OnboardingStep::Project if !has_project => "Skip for now",
            _ => "Continue",
        };
        let has_back = step.previous().is_some();

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(div().when(has_back, |slot| {
                slot.child(
                    Button::new("onboarding-back")
                        .small()
                        .ghost()
                        .label("Back")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.retreat_onboarding(window, cx);
                        })),
                )
            }))
            .child(
                div()
                    .id("onboarding-primary")
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(theme.primary)
                    .text_sm()
                    .text_color(theme.primary_foreground)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.advance_onboarding(window, cx);
                    }))
                    .child(primary_label),
            )
    }
}
