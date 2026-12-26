//! Rendering of the PR view: `gh` setup state, header, and the PR list.

use creso_github::{GhStatus, PullRequestSummary};
use creso_ui_shared::render_span;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::model::{Loadable, short_date, summary_badges};
use super::view::PullRequestsView;
use creso_ui_shared::view_helpers::{badge, card, hint_row, muted};

impl Render for PullRequestsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PullRequestsView");
        let body: AnyElement = match &self.gh {
            None => muted(tr!("git.shared.checking_the_github_cli"), cx).into_any_element(),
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
                        .label(tr!("common.back"))
                        .tooltip(tr!("git.pull_requests.back_to_all_pull_requests"))
                        .on_click(cx.listener(|view, _, window, cx| view.back_to_list(window, cx))),
                )
            })
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("git.pull_requests.pull_requests")),
            )
            .child(div().flex_1())
            .child(creso_ui_shared::documentation::pilot_docs_button("pr-docs"))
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
                    .label(tr!("common.refresh"))
                    .disabled(loading)
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            )
    }

    fn render_gh_setup(status: &GhStatus, cx: &Context<'_, Self>) -> Div {
        let (text, button) = match status {
            GhStatus::Missing => (
                tr!("git.pull_requests.the_github_cli_gh_is_not"),
                Button::new("pr-install-gh")
                    .small()
                    .primary()
                    .label(tr!("git.shared.install_gh"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.host.install_gh(window, cx);
                    })),
            ),
            GhStatus::SignedOut { .. } | GhStatus::Ready { .. } => (
                tr!("git.shared.the_github_cli_is_installed_but"),
                Button::new("pr-gh-login")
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
                    Button::new("pr-gh-recheck")
                        .small()
                        .ghost()
                        .label(tr!("git.shared.check_again"))
                        .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                ),
            )
    }

    fn render_list(&self, cx: &Context<'_, Self>) -> AnyElement {
        match &self.model.list {
            Loadable::Idle | Loadable::Loading => {
                muted(tr!("git.pull_requests.loading_pull_requests"), cx).into_any_element()
            }
            Loadable::Failed(err) => hint_row(
                LucideIcon::CircleAlert,
                tr!("git.pull_requests.could_not_load_pull_requests", err),
                cx,
            )
            .into_any_element(),
            Loadable::Ready(prs) if prs.is_empty() => hint_row(
                LucideIcon::Inbox,
                tr!("git.pull_requests.no_open_pull_requests"),
                cx,
            )
            .into_any_element(),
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
            .on_click(cx.listener(move |view, _, window, cx| view.open_pr(number, window, cx)))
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
                    .child(tr!(
                        "git.pull_requests.updated",
                        author = pr.author,
                        head = pr.head,
                        base = pr.base,
                        updated_at = short_date(&pr.updated_at)
                    )),
            )
    }
}
