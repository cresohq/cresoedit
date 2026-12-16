//! The "Creso Pilot" view of the fullscreen AI workspace.

use creso_pilot::{PilotEvent, PilotState};
use creso_ui_shared::render_span;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use super::PilotProject;
use super::label_picker::{LabelList, PickerSlot};
use super::view_settings::SettingsForm;
use crate::{WindowAction, WindowActions};
use creso_ui_shared::gh_status::SharedGhStatus;
use creso_ui_shared::selectable_markdown::MarkdownActions;
use creso_ui_shared::view_helpers::{Tone, badge, card, hint_row, muted};

pub struct PilotView {
    pub(super) pilot: Entity<PilotProject>,
    pub(super) host: WindowActions,
    markdown: MarkdownActions,
    pub(super) form: Option<SettingsForm>,
    /// The full-auto warning is open.
    pub(super) confirming: bool,
    /// "Archive all" waits for confirmation (results that still need the user).
    pub(super) confirming_archive_all: bool,
    /// The archived results are listed.
    pub(super) archive_open: bool,
    /// How many archived results are listed (newest first).
    pub(super) archive_shown: usize,
    /// How many queued issues are listed (in queue order).
    pub(super) queue_shown: usize,
    /// The repository's labels for the pickup label picker (fetched when the picker opens).
    pub(super) label_list: Entity<LabelList>,
    /// The pickup label picker, created when it first opens.
    pub(super) label_picker: Option<PickerSlot>,
    _observe: [Subscription; 2],
}

impl std::fmt::Debug for PilotView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PilotView")
            .field("pilot", &self.pilot)
            .finish_non_exhaustive()
    }
}

impl PilotView {
    pub fn new(
        pilot: Entity<PilotProject>,
        host: WindowActions,
        markdown: MarkdownActions,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let observe = cx.observe(&pilot, |_, _, cx| cx.notify());
        let label_list = cx.new(|_| LabelList::default());
        let observe_labels = cx.observe(&label_list, |_, _, cx| cx.notify());
        Self {
            pilot,
            host,
            markdown,
            form: None,
            confirming: false,
            confirming_archive_all: false,
            archive_open: false,
            archive_shown: super::view_archive::ARCHIVE_PAGE,
            queue_shown: super::view_sections::QUEUE_PAGE,
            label_list,
            label_picker: None,
            _observe: [observe, observe_labels],
        }
    }

    pub const fn pilot(&self) -> &Entity<PilotProject> {
        &self.pilot
    }

    /// Called when the view is shown: loads settings once, then the queue and test list.
    pub fn opened(&mut self, cx: &mut Context<'_, Self>) {
        let gh_checked = SharedGhStatus::refresh(cx);
        self.pilot.update(cx, |pilot, cx| {
            pilot.ensure_loaded(cx);
            pilot.ensure_archive_loaded(cx);
            pilot.reload_manual_tests(cx);
        });
        // Show the queue once `gh` is known to work (and the settings are loaded).
        let pilot = self.pilot.downgrade();
        cx.spawn(async move |_, cx| {
            if gh_checked.await.is_ready() {
                let _ = pilot.update(cx, |pilot, cx| {
                    if pilot.settings.is_none() {
                        pilot.queue_on_load = true;
                    } else if pilot.state == PilotState::Idle {
                        pilot.refresh_queue(cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn play(&mut self, cx: &mut Context<'_, Self>) {
        let confirmed = self
            .pilot
            .read(cx)
            .settings
            .as_ref()
            .is_some_and(|s| s.full_auto_confirmed);
        if !confirmed {
            self.confirming = true;
            cx.notify();
            return;
        }
        self.pilot
            .update(cx, |pilot, cx| pilot.dispatch(PilotEvent::Play, cx));
    }

    pub(super) fn confirm_full_auto(&mut self, cx: &mut Context<'_, Self>) {
        self.confirming = false;
        self.pilot.update(cx, |pilot, cx| {
            pilot.update_settings(|s| s.full_auto_confirmed = true, cx);
            pilot.dispatch(PilotEvent::Play, cx);
        });
        cx.notify();
    }

    /// "Back" next to the title while the settings are open (closes them without saving).
    fn settings_back_button(cx: &Context<'_, Self>) -> Button {
        Button::new("pilot-settings-back")
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::ChevronLeft).xsmall())
            .label("Back")
            .tooltip("Close the settings without saving")
            .on_click(cx.listener(|view, _, window, cx| view.toggle_settings(window, cx)))
    }

    fn render_header(&self, pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let state = pilot.state;
        let blocker = pilot.play_blocker(cx);
        let can_play = matches!(
            state,
            PilotState::Idle | PilotState::Paused | PilotState::Waiting { .. }
        ) || matches!(
            state,
            PilotState::Working {
                pause_requested: true,
                ..
            }
        );
        let tone = match state {
            PilotState::Idle | PilotState::Paused => Tone::Neutral,
            PilotState::Waiting { .. } | PilotState::Stopping { .. } => Tone::Warning,
            PilotState::Picking | PilotState::Working { .. } => Tone::Success,
        };
        let project_name = pilot
            .project
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .when(self.form.is_some(), |header| {
                header.child(Self::settings_back_button(cx))
            })
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Creso Pilot"),
            )
            .child(muted(project_name, cx))
            .child(badge(state.label(), tone, cx))
            .child(div().flex_1())
            // Run controls belong to the queue, not to the settings form.
            .when(self.form.is_none(), |header| {
                header            .child(
                    Button::new("pilot-play")
                        .small()
                        .primary()
                        .icon(Icon::new(LucideIcon::Play).xsmall())
                        .label(if matches!(state, PilotState::Waiting { .. }) {
                            "Retry now"
                        } else {
                            "Play"
                        })
                        .tooltip(blocker.unwrap_or("Work through the queue, one issue at a time"))
                        .disabled(!can_play || blocker.is_some())
                        .on_click(cx.listener(|view, _, _, cx| view.play(cx))),
                )
                .child(
                    Button::new("pilot-pause")
                        .small()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Pause).xsmall())
                        .label("Pause")
                        .tooltip("Finish the current issue, then stop picking new ones")
                        .disabled(matches!(
                            state,
                            PilotState::Idle | PilotState::Paused | PilotState::Stopping { .. }
                        ))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.pilot
                                .update(cx, |pilot, cx| pilot.dispatch(PilotEvent::Pause, cx));
                        })),
                )
                .child(
                    Button::new("pilot-stop")
                        .small()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Square).xsmall())
                        .label("Stop")
                        .tooltip("Cancel the current issue and give it back to the queue")
                        .disabled(state == PilotState::Idle)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.pilot
                                .update(cx, |pilot, cx| pilot.dispatch(PilotEvent::Stop, cx));
                        })),
                )
            })
            .child(creso_ui_shared::documentation::pilot_docs_button("pilot-docs"))
            .child(
                Button::new("pilot-settings")
                    .small()
                    .when(self.form.is_some(), ButtonVariants::danger)
                    .when(self.form.is_none(), ButtonVariants::ghost)
                    .icon(Icon::new(LucideIcon::Settings).xsmall())
                    .label(if self.form.is_some() {
                        "Close settings"
                    } else {
                        "Settings"
                    })
                    .on_click(cx.listener(|view, _, window, cx| view.toggle_settings(window, cx))),
            )
    }

    fn render_gh_hint(cx: &Context<'_, Self>) -> Option<Div> {
        let status = SharedGhStatus::cached(cx)?;
        if status.is_ready() {
            return None;
        }
        let missing = matches!(status, creso_github::GhStatus::Missing);
        Some(
            card(cx)
                .child(hint_row(LucideIcon::Info, status.describe(), cx))
                .child(
                    Button::new("pilot-gh-fix")
                        .small()
                        .primary()
                        .label(if missing {
                            "Install gh…"
                        } else {
                            "Sign in with gh auth login"
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let action = if missing {
                                WindowAction::InstallGitHubCli
                            } else {
                                WindowAction::SignInToGitHub
                            };
                            view.host.dispatch(action, window, cx);
                        })),
                ),
        )
    }

    fn render_confirm(cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("pilot-confirm-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.background.opacity(0.85))
            .occlude()
            .child(
                card(cx)
                    .max_w(px(520.0))
                    .p_4()
                    .gap_2()
                    .shadow_lg()
                    .child(hint_row(
                        LucideIcon::TriangleAlert,
                        "Agents run without asking",
                        cx,
                    ))
                    .child(div().text_sm().child(
                        "Creso Pilot runs agents in full-auto mode: they run commands, edit files, \
                         push branches, and (if you chose \"Merge into the base branch\") merge \
                         into it without asking you. Work happens in separate worktrees, but \
                         commands run with your permissions and can be dangerous. Only use it on \
                         repositories and issues you trust.",
                    ))
                    .child(muted(
                        "This confirmation is remembered for this project. You can revoke it in the Pilot settings.",
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_1()
                            .child(
                                Button::new("pilot-confirm-cancel")
                                    .small()
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.confirming = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("pilot-confirm-ok")
                                    .small()
                                    .danger()
                                    .label("I understand, start the Pilot")
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.confirm_full_auto(cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for PilotView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PilotView");
        let pilot = self.pilot.read(cx);
        let mut body = div().flex().flex_col().gap_3();
        if let Some(hint) = Self::render_gh_hint(cx) {
            body = body.child(hint);
        }
        if let Some(err) = &pilot.error {
            let copied = err.clone();
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(hint_row(LucideIcon::CircleAlert, err.clone(), cx))
                    .child(
                        Button::new("pilot-error-copy")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::Copy).xsmall())
                            .label("Copy")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    copied.clone(),
                                ));
                            }),
                    ),
            );
        }
        if pilot.settings.is_none() {
            body = body.child(muted("Loading Pilot settings…", cx));
        } else if let Some(form) = &self.form {
            body = body.child(
                div()
                    .flex()
                    .justify_center()
                    .w_full()
                    .child(self.render_settings(form, pilot, cx)),
            );
        } else {
            body = body
                .child(Self::render_current(pilot, cx))
                .child(self.render_queue(pilot, cx))
                .child(Self::render_results(pilot, cx))
                .child(self.render_archive(pilot, cx))
                .child(Self::render_manual_tests(pilot, &self.markdown, cx));
        }
        let header = self.render_header(pilot, cx);
        let mut root = div()
            .id("pilot-view")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .gap_3()
            .px_6()
            .py_3()
            .child(header)
            .child(
                div()
                    .id("pilot-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(body),
            );
        if self.confirming {
            root = root.child(Self::render_confirm(cx));
        } else if self.confirming_archive_all {
            root = root.child(self.render_archive_confirm(cx));
        }
        root
    }
}
