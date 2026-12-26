//! Rendering of the Actions view: `gh` setup state, header, and the run list.

use creso_github::{GhStatus, WorkflowRun};
use creso_ui_shared::render_span;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::model::state_tone;
use super::view::ActionsView;
use crate::pull_requests::model::{Loadable, short_date};
use creso_ui_shared::view_helpers::{badge, card, hint_row, muted};

impl Render for ActionsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("ActionsView");
        let body: AnyElement = if self.is_remote() {
            hint_row(
                LucideIcon::Info,
                tr!("git.github_actions.github_actions_is_not_available_for"),
                cx,
            )
            .into_any_element()
        } else {
            match &self.gh {
                None => muted(tr!("git.shared.checking_the_github_cli"), cx).into_any_element(),
                Some(status) if !status.is_ready() => {
                    Self::render_gh_setup(status, cx).into_any_element()
                }
                Some(_) if self.model.dispatch.is_some() => {
                    self.render_dispatch(cx).into_any_element()
                }
                Some(_) if self.model.selected.is_some() => {
                    self.render_detail(cx).into_any_element()
                }
                Some(_) => self.render_list(cx).into_any_element(),
            }
        };
        div()
            .id("actions-view")
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .gap_3()
            .px_6()
            .py_3()
            .child(self.render_header(cx))
            .child(
                div()
                    .id("actions-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}

impl ActionsView {
    fn render_header(&self, cx: &Context<'_, Self>) -> Div {
        let loading = self.model.runs.is_loading() || self.gh.is_none();
        let nested = self.model.selected.is_some() || self.model.dispatch.is_some();
        let ready = self.gh.as_ref().is_some_and(GhStatus::is_ready) && !self.is_remote();
        let repo = self.model.repo();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .when(nested, |header| {
                header.child(
                    Button::new("actions-back")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::ChevronLeft).xsmall())
                        .label(tr!("common.back"))
                        .tooltip(tr!("git.github_actions.back_to_all_workflow_runs"))
                        .on_click(cx.listener(|view, _, _, cx| {
                            if view.model.dispatch.is_some() {
                                view.close_dispatch(cx);
                            } else {
                                view.back_to_list(cx);
                            }
                        })),
                )
            })
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("git.github_actions.actions")),
            )
            .children(repo.map(|repo| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(repo.to_string())
            }))
            .child(div().flex_1())
            .when(ready && self.model.dispatch.is_none(), |header| {
                header.child(
                    Button::new("actions-dispatch")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Play).xsmall())
                        .label(tr!("git.shared.run_workflow"))
                        .tooltip(tr!("git.github_actions.start_a_workflow_that_has_a"))
                        .disabled(self.model.repo().is_none() || self.model.busy.is_some())
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_dispatch(window, cx);
                        })),
                )
            })
            .child(
                Button::new("actions-refresh")
                    .xsmall()
                    .ghost()
                    .icon(
                        Icon::new(if loading {
                            LucideIcon::LoaderCircle
                        } else {
                            LucideIcon::RefreshCw
                        })
                        .xsmall(),
                    )
                    .label(tr!("common.refresh"))
                    .disabled(loading || self.is_remote())
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            )
    }

    fn render_gh_setup(status: &GhStatus, cx: &Context<'_, Self>) -> Div {
        let (text, button) = match status {
            GhStatus::Missing => (
                tr!("git.github_actions.the_github_cli_gh_is_not"),
                Button::new("actions-install-gh")
                    .small()
                    .primary()
                    .label(tr!("git.shared.install_gh"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.host.install_gh(window, cx);
                    })),
            ),
            GhStatus::SignedOut { .. } | GhStatus::Ready { .. } => (
                tr!("git.shared.the_github_cli_is_installed_but"),
                Button::new("actions-gh-login")
                    .small()
                    .primary()
                    .label(tr!("git.shared.sign_in_with_gh_auth_login"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.host.sign_into_gh(window, cx);
                    })),
            ),
        };
        card(cx)
            .gap_2()
            .p_3()
            .child(hint_row(LucideIcon::Info, text, cx))
            .child(
                div().flex().flex_row().gap_2().child(button).child(
                    Button::new("actions-gh-recheck")
                        .small()
                        .ghost()
                        .label(tr!("git.shared.check_again"))
                        .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                ),
            )
    }

    fn render_list(&self, cx: &Context<'_, Self>) -> AnyElement {
        let mut root = div().flex().flex_col().gap_1p5();
        if let Some(notice) = &self.model.notice {
            root = root.child(super::detail::render_notice(notice, cx));
        }
        let content = match &self.model.runs {
            Loadable::Idle | Loadable::Loading => {
                muted(tr!("git.github_actions.loading_workflow_runs"), cx).into_any_element()
            }
            Loadable::Failed(err) => hint_row(
                LucideIcon::CircleAlert,
                tr!("git.github_actions.could_not_load_workflow_runs", err),
                cx,
            )
            .into_any_element(),
            Loadable::Ready(list) if list.runs.is_empty() => hint_row(
                LucideIcon::Inbox,
                tr!(
                    "git.github_actions.no_workflow_runs_in_yet",
                    repo = list.repo
                ),
                cx,
            )
            .into_any_element(),
            Loadable::Ready(list) => {
                let mut rows = div().flex().flex_col().gap_1p5();
                for run in list.runs.iter() {
                    rows = rows.child(Self::render_row(run, cx));
                }
                rows.into_any_element()
            }
        };
        root.child(content).into_any_element()
    }

    fn render_row(run: &WorkflowRun, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let id = run.id;
        card(cx)
            .id(("actions-run", id))
            .cursor_pointer()
            .hover(|style| style.bg(theme.list_hover))
            .on_click(cx.listener(move |view, _, _, cx| view.open_run(id, cx)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} #{}", run.workflow_name, run.number)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(run.title.clone()),
                    )
                    .child(badge(
                        creso_i18n::library_text(run.state_label()),
                        state_tone(run.status, run.conclusion),
                        cx,
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(run_meta(run)),
            )
    }
}

/// `main @ 0123456 · push · 2026-12-13` (plus the attempt after a rerun).
pub(super) fn run_meta(run: &WorkflowRun) -> String {
    let attempt = if run.attempt > 1 {
        tr!("git.github_actions.attempt", attempt = run.attempt)
    } else {
        String::new()
    };
    format!(
        "{} @ {} · {} · {}{attempt}",
        run.branch,
        run.short_sha(),
        run.event,
        short_date(&run.created_at)
    )
}
