//! The "Creso Pilot" view of the fullscreen AI workspace.

use creso_pilot::FleetEvent;
use creso_ui_shared::render_span;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use super::PilotProject;
use super::label_picker::{LabelMenu, LabelPicked};
use crate::{WindowAction, WindowActions};
use creso_ui_shared::gh_status::SharedGhStatus;
use creso_ui_shared::selectable_markdown::MarkdownActions;
use creso_ui_shared::view_helpers::{badge, card, hint_row, muted};

pub struct PilotView {
    pub(super) pilot: Entity<PilotProject>,
    pub(super) host: WindowActions,
    markdown: MarkdownActions,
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
    /// The pickup label picker of the queue header.
    pub(super) labels: Entity<LabelMenu>,
    _subscriptions: [Subscription; 3],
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
        let labels = cx.new(|cx| LabelMenu::new(pilot.clone(), cx));
        let subscriptions = [
            cx.observe(&pilot, |_, _, cx| cx.notify()),
            cx.observe(&labels, |_, _, cx| cx.notify()),
            cx.subscribe(&labels, |view, _, picked: &LabelPicked, cx| {
                view.apply_picked_label(picked.0.clone(), cx);
            }),
        ];
        Self {
            pilot,
            host,
            markdown,
            confirming: false,
            confirming_archive_all: false,
            archive_open: false,
            archive_shown: super::view_archive::ARCHIVE_PAGE,
            queue_shown: super::view_sections::QUEUE_PAGE,
            labels,
            _subscriptions: subscriptions,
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
                    } else if pilot.is_idle() {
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
            .update(cx, |pilot, cx| pilot.dispatch(FleetEvent::Play, cx));
    }

    pub(super) fn confirm_full_auto(&mut self, cx: &mut Context<'_, Self>) {
        self.confirming = false;
        self.pilot.update(cx, |pilot, cx| {
            pilot.update_settings(|s| s.full_auto_confirmed = true, cx);
            pilot.dispatch(FleetEvent::Play, cx);
        });
        cx.notify();
    }

    fn render_header(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let steps: Vec<creso_pilot::RunStep> =
            pilot.fleet.runs().values().map(|run| run.step).collect();
        let controls = super::fleet_view::header_controls(pilot.fleet.mode(), &steps);
        let blocker = pilot.play_blocker(cx);
        let play_tooltip = if pilot.fleet.max_parallel() > 1 {
            tr!(
                "pilot.pilot.work_through_the_queue_up_to",
                max_parallel = pilot.fleet.max_parallel()
            )
        } else {
            String::from(tr!("pilot.pilot.work_through_the_queue_one_issue"))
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
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Creso Pilot"),
            )
            .child(muted(project_name, cx))
            .child(badge(
                creso_i18n::library_text(pilot.fleet.label()),
                controls.tone,
                cx,
            ))
            .child(div().flex_1())
            .child(
                Button::new("pilot-play")
                    .small()
                    .primary()
                    .icon(Icon::new(LucideIcon::Play).xsmall())
                    .label(
                        if controls.play == Some(super::fleet_view::PlayButton::RetryNow) {
                            tr!("pilot.pilot.retry_now")
                        } else {
                            tr!("pilot.pilot.play")
                        },
                    )
                    .tooltip(blocker.map_or(play_tooltip, ToOwned::to_owned))
                    .disabled(controls.play.is_none() || blocker.is_some())
                    .on_click(cx.listener(|view, _, _, cx| view.play(cx))),
            )
            .child(
                Button::new("pilot-pause")
                    .small()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Pause).xsmall())
                    .label(tr!("pilot.pilot.pause"))
                    .tooltip(tr!("pilot.pilot.finish_the_running_issues_then_stop"))
                    .disabled(!controls.can_pause)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pilot
                            .update(cx, |pilot, cx| pilot.dispatch(FleetEvent::Pause, cx));
                    })),
            )
            .child(
                Button::new("pilot-stop")
                    .small()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Square).xsmall())
                    .label(tr!("pilot.shared.stop"))
                    .tooltip(tr!("pilot.pilot.cancel_every_running_issue_and_give"))
                    .disabled(!controls.can_stop)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pilot
                            .update(cx, |pilot, cx| pilot.dispatch(FleetEvent::Stop, cx));
                    })),
            )
            .child(creso_ui_shared::documentation::pilot_docs_button(
                "pilot-docs",
            ))
            .child(
                Button::new("pilot-settings")
                    .debug_selector(|| String::from("pilot-settings"))
                    .small()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Settings).xsmall())
                    .label(tr!("pilot.pilot.settings"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.host
                            .dispatch(WindowAction::OpenPilotSettings, window, cx);
                    })),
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
                .child(hint_row(
                    LucideIcon::Info,
                    creso_i18n::library_text(&status.describe()).to_owned(),
                    cx,
                ))
                .child(
                    Button::new("pilot-gh-fix")
                        .small()
                        .primary()
                        .label(if missing {
                            tr!("pilot.pilot.install_gh")
                        } else {
                            tr!("pilot.pilot.sign_in_with_gh_auth_login")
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
                        tr!("pilot.pilot.agents_run_without_asking"),
                        cx,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .child(tr!("pilot.pilot.creso_pilot_runs_agents_in_full")),
                    )
                    .child(muted(
                        tr!("pilot.pilot.this_confirmation_is_remembered_for"),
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
                                    .label(tr!("common.cancel"))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.confirming = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("pilot-confirm-ok")
                                    .small()
                                    .danger()
                                    .label(tr!("pilot.pilot.i_understand_start_the_pilot"))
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
        if let Some(err) = pilot.error.as_ref().or(pilot.load_problem.as_ref()) {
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
                            .label(tr!("common.copy"))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    copied.clone(),
                                ));
                            }),
                    ),
            );
        }
        if pilot.settings.is_none() {
            body = body.child(muted(tr!("pilot.pilot.loading_pilot_settings"), cx));
        } else {
            body = body
                .child(Self::render_runs(pilot, cx))
                .children(Self::render_left_behind(pilot, cx))
                .child(self.render_queue(pilot, cx))
                .child(Self::render_results(pilot, cx))
                .child(self.render_archive(pilot, cx))
                .child(Self::render_manual_tests(pilot, &self.markdown, cx));
        }
        let header = Self::render_header(pilot, cx);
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
