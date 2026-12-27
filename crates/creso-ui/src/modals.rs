//! Floating native GPUI modals:
//! - Spotlight-style centered Quick Open (`Cmd+T` / `Cmd+P`) with open-tab switching when empty
//! - Native Settings modal (`Cmd+,` / macOS menu bar → Settings…)
//! - Git Branch Switcher (`Cmd+Shift+B`)

use std::path::PathBuf;

use std::ops::Range;

use creso_core::DocumentId;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::color_picker::ColorPickerState;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, ParentElement, ScrollHandle, Stateful, StatefulInteractiveElement,
    Styled, Subscription, Window, div, px, rgba,
};

use crate::actions::MODAL_LIST_CONTEXT;
use crate::onboarding::OnboardingState;
use crate::settings_modal::SettingsModalState;
use crate::workspace::CresoWorkspace;

mod branches;
mod confirm_dialog;
pub(crate) mod git_dialog;
mod quick_open;
pub(crate) mod shell;

pub(crate) use branches::{BranchCreation, BranchPickerMode};
pub(crate) use confirm_dialog::ConfirmDialog;
pub(crate) use git_dialog::GitDialogState;
pub(crate) use quick_open::{QUICK_OPEN_LIMIT, QuickOpenItem};
pub(crate) use shell::modal_card;

/// Active overlay modal shown on top of the workspace.
pub(crate) enum ActiveModal {
    /// Spotlight-style centered fuzzy file finder & open-tab switcher (`Cmd+T` / `Cmd+P`).
    QuickOpen {
        input: Entity<InputState>,
        selected_index: usize,
        scroll: ScrollHandle,
        _subscription: Subscription,
    },
    /// Git branch switcher & branch creator (`Cmd+Shift+B`).
    BranchSwitcher {
        input: Entity<InputState>,
        selected_index: usize,
        scroll: ScrollHandle,
        mode: BranchPickerMode,
        repo_root: PathBuf,
        _subscription: Subscription,
    },
    /// Name a new branch based on HEAD, a branch, or a commit.
    CreateBranch(BranchCreation),
    /// Rename an active agent chat tab.
    RenameAgentChat {
        local_id: creso_agents::LocalSessionId,
        input: Entity<InputState>,
        _subscription: Subscription,
    },
    /// Rename a saved project and its folder.
    RenameProject(Box<crate::project_rename::RenameProjectModal>),
    /// Pick or create a Git author profile for the current repository.
    GitProfilePicker {
        label_input: Entity<InputState>,
        name_input: Entity<InputState>,
        email_input: Entity<InputState>,
    },
    ThemePicker {
        scroll: gpui_kit::ScrollHandle,
        input: Entity<InputState>,
        selected: Option<String>,
        _subscription: Subscription,
    },
    /// Color picker for a color literal under the cursor / status-bar chip.
    ColorPicker {
        doc_id: DocumentId,
        range: Range<usize>,
        original_literal: String,
        document_revision: u64,
        picker: Entity<ColorPickerState>,
        _subscription: Subscription,
    },
    /// Native Settings UI (`Cmd+,` / macOS menu bar → Settings…).
    Settings(Box<SettingsModalState>),
    /// Cursor / VS Code-style Git error or confirmation dialog.
    GitDialog(GitDialogState),
    /// First-run and re-runnable setup wizard.
    Onboarding(Box<OnboardingState>),
    /// Recorded versions of one file with a diff preview (Local History).
    LocalHistory(Box<crate::local_history::LocalHistoryModal>),
    /// Conflict-aware turn-undo modal with per-file Local History links.
    TurnUndo(Box<crate::local_history::TurnUndoModal>),
    /// Problems that language tools report for open files.
    Problems {
        view: Entity<crate::language_tools::problems::ProblemsView>,
        _subscription: Subscription,
    },
    /// Run Task picker with the project's saved tasks.
    RunTask {
        picker: Entity<crate::tasks::TaskPicker>,
        _subscription: Subscription,
    },
    /// Offer to install a formatter that is not installed (Format Document, Format on save).
    FormatterInstall {
        prompt: Entity<crate::formatter_install::FormatterInstall>,
        _subscription: Subscription,
    },
    /// Connect to SSH Host: log in and pick the remote folder to open as a project.
    SshConnect {
        dialog: Entity<crate::ssh_remote::SshConnectDialog>,
        _subscription: Subscription,
    },
    /// Ask whether a project's own formatter (`node_modules/.bin/prettier`) may run.
    LocalFormatter(Box<crate::workspace::formatting::LocalFormatterPrompt>),
    /// Pick list or form shown by an extension.
    ExtensionDialog {
        view: Entity<crate::extension_dialogs::DialogView>,
        _subscription: Subscription,
    },
    /// Find References list, Rename Symbol input and preview.
    Navigation(crate::language_tools::navigation::NavigationModal),
    /// Disambiguation picker when Go-to-Definition finds multiple equally ranked targets.
    DefinitionPicker {
        symbol: String,
        targets: Vec<creso_projects::DefinitionTarget>,
        /// The extension that found the targets, shown instead of their kind.
        source: Option<gpui_kit::SharedString>,
        selected_index: usize,
        scroll: ScrollHandle,
        focus_handle: FocusHandle,
    },
}

/// Builds the canonical full-window modal backdrop shared by every floating overlay in CresoEdit.
///
/// Guarantees `.occlude()`, vertical/horizontal centering, plus scroll-wheel and mouse-down
/// propagation blocking so hovering or scrolling anywhere inside an overlay can never bleed
/// through to background editors or sidebars. Window buttons the app draws itself stay above it
/// ([`crate::window_chrome::buttons_above_modal`]).
pub(crate) fn modal_backdrop(
    id: impl Into<ElementId>,
    on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x0000_0088))
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(on_dismiss)
}

impl CresoWorkspace {
    pub(crate) fn render_active_modal(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        render_span!("render_active_modal");
        let modal = self.modal.active.as_ref()?;

        let card = match modal {
            ActiveModal::ColorPicker { doc_id, picker, .. } => {
                return Some(Self::render_color_picker_modal(*doc_id, picker, cx));
            }
            ActiveModal::QuickOpen {
                input,
                selected_index,
                scroll,
                ..
            } => self
                .render_spotlight_quick_open_card(input, *selected_index, scroll, cx)
                .into_any_element(),
            ActiveModal::BranchSwitcher {
                input,
                selected_index,
                scroll,
                mode,
                repo_root,
                ..
            } => self
                .render_branch_switcher_card(input, *selected_index, scroll, mode, repo_root, cx)
                .into_any_element(),
            ActiveModal::CreateBranch(form) => {
                self.render_create_branch_card(form, cx).into_any_element()
            }
            ActiveModal::RenameAgentChat { input, .. } => {
                Self::render_rename_agent_chat_card(input, cx).into_any_element()
            }
            ActiveModal::RenameProject(modal) => {
                crate::project_rename::render_rename_project_card(modal, cx).into_any_element()
            }
            ActiveModal::GitProfilePicker {
                label_input,
                name_input,
                email_input,
            } => self
                .render_git_profile_picker_card(label_input, name_input, email_input, cx)
                .into_any_element(),
            ActiveModal::ThemePicker {
                input,
                selected,
                scroll,
                ..
            } => {
                Self::render_theme_picker(input, selected.as_deref(), scroll, cx).into_any_element()
            }
            ActiveModal::Settings(settings) => {
                self.render_settings_card(settings, cx).into_any_element()
            }
            ActiveModal::GitDialog(dialog) => {
                Self::render_git_dialog_card(dialog, cx).into_any_element()
            }
            ActiveModal::Onboarding(_) => self.render_onboarding_modal(cx),
            ActiveModal::LocalHistory(modal) => {
                Self::render_local_history_card(modal, cx).into_any_element()
            }
            ActiveModal::TurnUndo(modal) => {
                crate::local_history::render_turn_undo_card(modal, cx).into_any_element()
            }
            ActiveModal::RunTask { picker, .. } => picker.clone().into_any_element(),
            ActiveModal::Problems { view, .. } => view.clone().into_any_element(),
            ActiveModal::Navigation(modal) => modal.element(),
            ActiveModal::FormatterInstall { prompt, .. } => prompt.clone().into_any_element(),
            ActiveModal::SshConnect { dialog, .. } => dialog.clone().into_any_element(),
            ActiveModal::ExtensionDialog { view, .. } => view.clone().into_any_element(),
            ActiveModal::LocalFormatter(prompt) => {
                crate::workspace::formatting::render_local_formatter_card(prompt, cx)
                    .into_any_element()
            }
            ActiveModal::DefinitionPicker {
                symbol,
                targets,
                source,
                selected_index,
                scroll,
                focus_handle,
            } => Self::render_definition_picker_card(
                symbol,
                targets,
                source.as_ref(),
                *selected_index,
                scroll,
                focus_handle,
                cx,
            )
            .into_any_element(),
        };
        Some(Self::wrap_modal_backdrop(card, cx))
    }

    fn wrap_modal_backdrop(card: AnyElement, cx: &Context<'_, Self>) -> AnyElement {
        modal_backdrop(
            "modal-backdrop",
            cx.listener(|this, _, window, cx| {
                this.dismiss_modal(window, cx);
            }),
        )
        .key_context(MODAL_LIST_CONTEXT)
        .child(card)
        .into_any_element()
    }

    fn render_rename_agent_chat_card(
        input: &Entity<InputState>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let can_submit = !input.read(cx).value().trim().is_empty();

        div()
            .id("rename-agent-chat-card")
            .flex()
            .flex_col()
            .w(px(420.0))
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(tr!("dialogs.modals.rename_chat")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("dialogs.modals.choose_a_name_that_stays_even")),
            )
            .child(Input::new(input))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-rename-agent-chat")
                            .small()
                            .ghost()
                            .label(tr!("common.cancel"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("submit-rename-agent-chat")
                            .small()
                            .primary()
                            .label(tr!("common.rename"))
                            .disabled(!can_submit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_rename_agent_chat(window, cx);
                            })),
                    ),
            )
    }

    fn render_git_profile_current_row(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let body_text = theme.popover_foreground;
        let cta_surface = theme.primary;
        let cta_text = theme.primary_foreground;
        let current_identity = self.git.identity.as_ref().map_or_else(
            || String::from(tr!("dialogs.modals.no_identity")),
            creso_git::GitIdentity::display_label,
        );
        let can_save_current = self.git.identity.as_ref().is_some_and(|identity| {
            identity.is_complete()
                && crate::workspace::git_profiles::find_matching_git_profile(
                    identity,
                    &self.config.git_profiles,
                )
                .is_none()
        });

        let mut row = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(body_text)
                    .child(tr!("dialogs.modals.current", current_identity)),
            );
        if can_save_current {
            row = row.child(
                div()
                    .id("git-profile-save-current")
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .bg(cta_surface)
                    .text_xs()
                    .text_color(cta_text)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let label =
                            if let Some(ActiveModal::GitProfilePicker { label_input, .. }) =
                                &this.modal.active
                            {
                                label_input.read(cx).value().to_string()
                            } else {
                                String::new()
                            };
                        this.dismiss_modal(window, cx);
                        this.save_current_git_identity(Some(&label), window, cx);
                    }))
                    .child(tr!("dialogs.modals.save_current")),
            );
        }
        row
    }

    fn render_git_profile_picker_card(
        &self,
        label_input: &Entity<InputState>,
        name_input: &Entity<InputState>,
        email_input: &Entity<InputState>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let surface = theme.popover;
        let border_color = theme.border;
        let body_text = theme.popover_foreground;
        let muted_text = theme.muted_foreground;
        let cta_surface = theme.primary;
        let cta_text = theme.primary_foreground;

        div()
            .id("git-profile-picker-card")
            .flex()
            .flex_col()
            .w(px(520.0))
            .bg(surface)
            .text_color(body_text)
            .border_1()
            .border_color(border_color)
            .rounded_lg()
            .p_3()
            .gap_2()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_xs()
                    .text_color(muted_text)
                    .child(tr!("dialogs.modals.git_profile_per_repository")),
            )
            .child(self.render_git_profile_current_row(cx))
            .child(self.render_git_profile_list(cx))
            .child(
                div()
                    .text_xs()
                    .text_color(muted_text)
                    .child(tr!("dialogs.modals.add_profile")),
            )
            .child(Input::new(label_input))
            .child(Input::new(name_input))
            .child(Input::new(email_input))
            .child(
                div()
                    .id("git-profile-add-apply")
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(cta_surface)
                    .text_xs()
                    .text_color(cta_text)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let (label, name, email) = if let Some(ActiveModal::GitProfilePicker {
                            label_input,
                            name_input,
                            email_input,
                        }) = &this.modal.active
                        {
                            (
                                label_input.read(cx).value().to_string(),
                                name_input.read(cx).value().to_string(),
                                email_input.read(cx).value().to_string(),
                            )
                        } else {
                            return;
                        };
                        this.dismiss_modal(window, cx);
                        this.add_git_profile(&label, &name, &email, true, window, cx);
                    }))
                    .child(tr!("dialogs.modals.save_apply")),
            )
    }

    fn render_git_profile_list(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let surface = theme.popover;
        let body_text = theme.popover_foreground;
        let muted_text = theme.muted_foreground;
        let hover = theme.sidebar_accent;
        let danger = theme.danger;
        let active_id = self
            .git
            .repo
            .as_ref()
            .and_then(|repo| {
                self.config
                    .git_profile_bindings
                    .get(&repo.root().to_string_lossy().to_string())
                    .cloned()
            })
            .or_else(|| {
                self.git
                    .identity
                    .as_ref()
                    .and_then(|identity| {
                        crate::workspace::git_profiles::find_matching_git_profile(
                            identity,
                            &self.config.git_profiles,
                        )
                    })
                    .map(|profile| profile.id.clone())
            });

        let mut list = div()
            .id("git-profile-list")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(280.0))
            .overflow_y_scroll();
        if self.config.git_profiles.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(muted_text)
                    .child(tr!("dialogs.modals.no_saved_profiles_yet_add_one")),
            );
        } else {
            for (idx, profile) in self.config.git_profiles.iter().enumerate() {
                let id = profile.id.clone();
                let id_delete = profile.id.clone();
                let is_active = active_id.as_deref() == Some(profile.id.as_str());
                let title = format!("{} — {} <{}>", profile.label, profile.name, profile.email);
                list = list.child(
                    div()
                        .id(("git-profile-row", idx))
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .bg(if is_active { hover } else { surface })
                        .hover(move |s| s.bg(hover))
                        .child(
                            div()
                                .id(("git-profile-apply", idx))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dismiss_modal(window, cx);
                                    this.apply_git_profile(&id, window, cx);
                                }))
                                .child(div().truncate().text_xs().text_color(body_text).child(
                                    if is_active {
                                        format!("● {title}")
                                    } else {
                                        title
                                    },
                                )),
                        )
                        .child(
                            div()
                                .id(("git-profile-delete", idx))
                                .flex_shrink_0()
                                .px_1()
                                .text_xs()
                                .text_color(danger)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_git_profile(&id_delete, cx);
                                }))
                                .child("×"),
                        ),
                );
            }
        }
        list
    }
}
