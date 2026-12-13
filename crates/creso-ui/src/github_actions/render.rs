//! Rendering of the Actions view: `gh` setup state, header, and the run list.

use creso_github::{GhStatus, WorkflowRun};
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
use crate::pull_requests::ui::{badge, card, hint_row, muted};

impl Render for ActionsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("ActionsView");
        let body: AnyElement = if self.is_remote() {
            hint_row(
                LucideIcon::Info,
                "GitHub Actions is not available for SSH projects.",
                cx,
            )
            .into_any_element()
        } else {
            match &self.gh {
                None => muted("Checking the GitHub CLI…", cx).into_any_element(),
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
                        .label("Back")
                        .tooltip("Back to all workflow runs")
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
                    .child("Actions"),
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
                        .label("Run workflow…")
                        .tooltip("Start a workflow that has a workflow_dispatch trigger")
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
                    .label("Refresh")
                    .disabled(loading || self.is_remote())
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            )
    }

    fn render_gh_setup(status: &GhStatus, cx: &Context<'_, Self>) -> Div {
        let (text, button) = match status {
            GhStatus::Missing => (
                "The GitHub CLI (gh) is not installed. CresoEdit uses it for GitHub Actions.",
                Button::new("actions-install-gh")
                    .small()
                    .primary()
                    .label("Install gh…")
                    .on_click(cx.listener(|view, _, window, cx| {
                        let _ = view.workspace.update(cx, |_, cx| {
                            crate::workspace::pull_requests::install_gh_cli(window, cx);
                        });
                    })),
            ),
            GhStatus::SignedOut { .. } | GhStatus::Ready { .. } => (
                "The GitHub CLI is installed but not signed in.",
                Button::new("actions-gh-login")
                    .small()
                    .primary()
                    .label("Sign in with gh auth login")
                    .on_click(cx.listener(|view, _, window, cx| {
                        let _ = view.workspace.update(cx, |ws, cx| {
                            crate::workspace::pull_requests::run_gh_auth_login(ws, window, cx);
                        });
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
                        .label("Check again")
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
                muted("Loading workflow runs…", cx).into_any_element()
            }
            Loadable::Failed(err) => hint_row(
                LucideIcon::CircleAlert,
                format!("Could not load workflow runs: {err}"),
                cx,
            )
            .into_any_element(),
            Loadable::Ready(list) if list.runs.is_empty() => hint_row(
                LucideIcon::Inbox,
                format!("No workflow runs in {} yet.", list.repo),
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
                        run.state_label(),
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
        format!(" · attempt {}", run.attempt)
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
