//! Rendering of the PR view: `gh` setup state, header, and the PR list.

use creso_github::{GhStatus, PullRequestSummary};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::model::{Loadable, short_date, summary_badges};
use super::ui::{badge, card, hint_row, muted};
use super::view::PullRequestsView;

impl Render for PullRequestsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PullRequestsView");
        let body: AnyElement = match &self.gh {
            None => muted("Checking the GitHub CLI…", cx).into_any_element(),
            Some(status) if !status.is_ready() => {
                Self::render_gh_setup(status, cx).into_any_element()
            }
            Some(_) if self.model.selected.is_some() => self.render_detail(cx).into_any_element(),
            Some(_) => self.render_list(cx).into_any_element(),
        };
        div()
            .id("pull-requests-view")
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
                    .id("pull-requests-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}

impl PullRequestsView {
    fn render_header(&self, cx: &Context<'_, Self>) -> Div {
        let loading = self.model.list.is_loading() || self.gh.is_none();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .when(self.model.selected.is_some(), |header| {
                header.child(
                    Button::new("pr-back")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::ChevronLeft).xsmall())
                        .label("Back")
                        .tooltip("Back to all pull requests")
                        .on_click(cx.listener(|view, _, _, cx| view.back_to_list(cx))),
                )
            })
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Pull requests"),
            )
            .child(div().flex_1())
            .child(crate::pilot::docs_button("pr-docs"))
            .child(
                Button::new("pr-refresh")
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
                    .disabled(loading)
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            )
    }

    fn render_gh_setup(status: &GhStatus, cx: &Context<'_, Self>) -> Div {
        let (text, button) = match status {
            GhStatus::Missing => (
                "The GitHub CLI (gh) is not installed. CresoEdit uses it for pull requests and Creso Pilot.",
                Button::new("pr-install-gh")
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
                Button::new("pr-gh-login")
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
                    Button::new("pr-gh-recheck")
                        .small()
                        .ghost()
                        .label("Check again")
                        .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                ),
            )
    }

    fn render_list(&self, cx: &Context<'_, Self>) -> AnyElement {
        match &self.model.list {
            Loadable::Idle | Loadable::Loading => {
                muted("Loading pull requests…", cx).into_any_element()
            }
            Loadable::Failed(err) => hint_row(
                LucideIcon::CircleAlert,
                format!("Could not load pull requests: {err}"),
                cx,
            )
            .into_any_element(),
            Loadable::Ready(prs) if prs.is_empty() => {
                hint_row(LucideIcon::Inbox, "No open pull requests.", cx).into_any_element()
            }
            Loadable::Ready(prs) => {
                let mut list = div().flex().flex_col().gap_1p5();
                for pr in prs.iter() {
                    list = list.child(Self::render_row(pr, cx));
                }
                list.into_any_element()
            }
        }
    }

    fn render_row(pr: &PullRequestSummary, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let number = pr.number;
        let mut badges = div().flex().flex_row().flex_wrap().gap_1();
        for (label, tone) in summary_badges(pr) {
            badges = badges.child(badge(label, tone, cx));
        }
        card(cx)
            .id(("pr-row", number))
            .cursor_pointer()
            .hover(|style| style.bg(theme.list_hover))
            .on_click(cx.listener(move |view, _, _, cx| view.open_pr(number, cx)))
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
                            .child(format!("#{number}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(pr.title.clone()),
                    )
                    .child(badges),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} · {} → {} · updated {}",
                        pr.author,
                        pr.head,
                        pr.base,
                        short_date(&pr.updated_at)
                    )),
            )
    }
}
