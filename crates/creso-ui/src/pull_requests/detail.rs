//! Rendering of one pull request: header, actions, description, checks, reviews, files.

use std::sync::Arc;

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_github::{CheckState, MergeMethod, PullRequestDetail};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, FontWeight, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, div,
};

use super::model::{Loadable, Notice, Tone, short_date, summary_badges};
use super::ui::{badge, card, hint_row, muted, section_title, tone_color};
use super::view::{PrAction, PullRequestsView};
use crate::agent_registry::SharedCliState;
use crate::app_state::SharedAgentProfiles;

/// Providers that can review right now (enabled and installed).
fn review_providers(cx: &App) -> Vec<ProviderId> {
    let (Some(profiles), Some(cli)) = (
        cx.try_global::<SharedAgentProfiles>(),
        cx.try_global::<SharedCliState>(),
    ) else {
        return Vec::new();
    };
    ALL_PROVIDERS
        .into_iter()
        .filter(|p| profiles.config.is_provider_enabled(*p) && cli.is_installed(*p))
        .collect()
}

impl PullRequestsView {
    pub(super) fn render_detail(&self, cx: &Context<'_, Self>) -> AnyElement {
        let mut root = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.render_detail_header(cx));
        match &self.model.detail {
            Loadable::Idle | Loadable::Loading => {
                root = root.child(muted("Loading pull request…", cx));
            }
            Loadable::Failed(err) => {
                root = root.child(hint_row(
                    LucideIcon::CircleAlert,
                    format!("Could not load the pull request: {err}"),
                    cx,
                ));
            }
            Loadable::Ready(detail) => {
                root = root
                    .child(self.render_actions(cx))
                    .child(self.render_composer(cx))
                    .child(render_description(detail, cx))
                    .child(Self::render_files(detail, cx))
                    .child(render_checks(detail, cx))
                    .child(render_conversation(detail, cx));
            }
        }
        root.into_any_element()
    }

    fn render_detail_header(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut header = div().flex().flex_col().gap_1().child(
            Button::new("pr-back")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::ChevronLeft).xsmall())
                .label("All pull requests")
                .on_click(cx.listener(|view, _, _, cx| view.back_to_list(cx))),
        );
        let Some(pr) = self.model.selected_summary() else {
            return header;
        };
        let mut badges = div().flex().flex_row().flex_wrap().gap_1();
        for (label, tone) in summary_badges(pr) {
            badges = badges.child(badge(label, tone, cx));
        }
        let url = pr.url.clone();
        header = header
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{} #{}", pr.title, pr.number)),
                    )
                    .child(
                        Button::new("pr-open-web")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
                            .label("GitHub")
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} wants to merge {} into {}",
                        pr.author, pr.head, pr.base
                    ))
                    .child(badges),
            );
        if let Some(notice) = &self.model.notice {
            header = header.child(self.render_notice(notice, pr.is_cross_repository, cx));
        }
        header
    }

    /// Result line with a Copy button; a failed merge also offers an agent to fix and merge.
    fn render_notice(&self, notice: &Notice, fork: bool, cx: &Context<'_, Self>) -> Div {
        let tone = if notice.ok {
            Tone::Success
        } else {
            Tone::Danger
        };
        let text = notice.text.clone();
        let mut actions = div().flex().flex_row().gap_1().child(
            Button::new("pr-notice-copy")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Copy).xsmall())
                .label("Copy")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }),
        );
        if notice.failed_merge {
            let view = cx.weak_entity();
            actions = actions.child(
                Button::new("pr-fix-merge")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Bot).xsmall())
                    .label("Fix and merge with agent ▾")
                    .disabled(fork || self.model.busy.is_some())
                    .tooltip(if fork {
                        "The PR comes from a fork; an agent cannot push to it"
                    } else {
                        "An agent resolves what blocks the merge in a separate worktree, then merges"
                    })
                    .dropdown_menu(move |mut menu, _, cx| {
                        let providers = review_providers(cx);
                        if providers.is_empty() {
                            return menu
                                .item(PopupMenuItem::new("No agent CLI installed").disabled(true));
                        }
                        for provider in providers {
                            let view = view.clone();
                            menu = menu.item(PopupMenuItem::new(provider.display_name()).on_click(
                                move |_, window, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        view.fix_merge_with_agent(provider, window, cx);
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .text_color(tone_color(tone, cx))
                    .child(notice.text.clone()),
            )
            .child(actions)
    }

    fn render_actions(&self, cx: &Context<'_, Self>) -> Div {
        let busy = self.model.busy.is_some();
        let method = self.model.merge_method;
        let delete_branch = self.model.delete_branch;
        let view = cx.weak_entity();
        let review_view = view.clone();
        let mut bar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(
                Button::new("pr-checkout")
                    .small()
                    .ghost()
                    .label("Check out")
                    .tooltip("Switch this project to the PR branch (open editors are protected)")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| view.checkout(window, cx))),
            )
            .child(
                Button::new("pr-review-agent")
                    .small()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Bot).xsmall())
                    .label("Review with agent ▾")
                    .disabled(busy)
                    .dropdown_menu(move |mut menu, _, cx| {
                        let providers = review_providers(cx);
                        if providers.is_empty() {
                            return menu
                                .item(PopupMenuItem::new("No agent CLI installed").disabled(true));
                        }
                        for provider in providers {
                            let view = review_view.clone();
                            menu = menu.item(PopupMenuItem::new(provider.display_name()).on_click(
                                move |_, window, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        view.review_with_agent(provider, window, cx);
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            )
            .child(div().flex_1());
        let merge_view = view;
        bar = bar.child(
            Button::new("pr-merge-options")
                .small()
                .ghost()
                .label(format!("{} ▾", method.label()))
                .disabled(busy)
                .dropdown_menu(move |mut menu, _, _| {
                    for option in MergeMethod::ALL {
                        let view = merge_view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(option.label())
                                .checked(option == method)
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        view.set_merge_method(option, cx);
                                    });
                                }),
                        );
                    }
                    let view = merge_view.clone();
                    menu.separator().item(
                        PopupMenuItem::new("Delete branch after merge")
                            .checked(delete_branch)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, Self::toggle_delete_branch);
                            }),
                    )
                }),
        );
        bar.child(
            Button::new("pr-merge")
                .small()
                .primary()
                .label(self.model.busy.unwrap_or("Merge"))
                .disabled(busy)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.run_action(PrAction::Merge, window, cx);
                })),
        )
    }

    fn render_composer(&self, cx: &Context<'_, Self>) -> Div {
        let busy = self.model.busy.is_some();
        let own = self.selected_pr_is_own();
        let button = |id: &'static str, label: &'static str, action: PrAction| {
            let blocked = own && action != PrAction::Comment;
            Button::new(id)
                .small()
                .ghost()
                .label(label)
                .disabled(busy || blocked)
                .when(blocked, |button| {
                    button.tooltip("GitHub does not allow this on your own pull request")
                })
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.run_action(action, window, cx);
                }))
        };
        card(cx)
            .gap_1p5()
            .child(Textarea::new(&self.message))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_1()
                    .child(button("pr-comment", "Comment", PrAction::Comment))
                    .child(button(
                        "pr-request-changes",
                        "Request changes",
                        PrAction::RequestChanges,
                    ))
                    .child(button("pr-approve", "Approve", PrAction::Approve)),
            )
    }

    fn render_files(detail: &Arc<PullRequestDetail>, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut section = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(section_title(format!("FILES ({})", detail.files.len()), cx));
        for (index, file) in detail.files.iter().enumerate() {
            let path = file.path.clone();
            section = section.child(
                div()
                    .id(("pr-file", index))
                    .flex()
                    .flex_row()
                    .gap_2()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.list_hover))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_file_diff(&path, window, cx);
                    }))
                    .child(div().flex_1().text_sm().truncate().child(file.path.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.success)
                            .child(format!("+{}", file.additions)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.danger)
                            .child(format!("-{}", file.deletions)),
                    ),
            );
        }
        section
    }
}

fn render_description(detail: &PullRequestDetail, cx: &App) -> Div {
    let body = if detail.body.trim().is_empty() {
        String::from("_No description._")
    } else {
        detail.body.clone()
    };
    card(cx).child(
        TextView::markdown(("pr-body", detail.summary.number), body)
            .selectable(true)
            .on_link_click(|url, _, _, cx| cx.open_url(url.as_ref())),
    )
}

fn render_checks(detail: &PullRequestDetail, cx: &App) -> Div {
    let mut section = div().flex().flex_col().gap_0p5().child(section_title(
        format!("CHECKS ({})", detail.checks.len()),
        cx,
    ));
    for check in &detail.checks {
        let (icon, tone) = match check.state {
            CheckState::Passing => (LucideIcon::CircleCheck, Tone::Success),
            CheckState::Failing => (LucideIcon::CircleX, Tone::Danger),
            CheckState::Pending => (LucideIcon::LoaderCircle, Tone::Warning),
            CheckState::None => (LucideIcon::Info, Tone::Neutral),
        };
        section = section.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .text_sm()
                .child(Icon::new(icon).xsmall().text_color(tone_color(tone, cx)))
                .child(check.name.clone()),
        );
    }
    section
}

fn render_conversation(detail: &PullRequestDetail, cx: &App) -> Div {
    let theme = cx.theme();
    let count = detail.reviews.len() + detail.comments.len();
    let mut section = div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(section_title(format!("REVIEWS & COMMENTS ({count})"), cx));
    let number = detail.summary.number;
    let entry = |key: usize, meta: String, body: &str| {
        card(cx)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(meta),
            )
            .when_some(
                (!body.trim().is_empty()).then(|| body.to_owned()),
                |card, body| {
                    card.child(
                        TextView::markdown(("pr-comment", number * 10_000 + key as u64), body)
                            .selectable(true)
                            .on_link_click(|url, _, _, cx| cx.open_url(url.as_ref())),
                    )
                },
            )
    };
    for (index, review) in detail.reviews.iter().enumerate() {
        let meta = format!(
            "{} · {} · {}",
            review.author,
            review.state.to_lowercase().replace('_', " "),
            short_date(&review.submitted_at)
        );
        section = section.child(entry(index, meta, &review.body));
    }
    for (index, comment) in detail.comments.iter().enumerate() {
        let location = comment
            .location
            .as_ref()
            .map_or_else(String::new, |(path, line)| {
                line.map_or_else(|| format!(" · {path}"), |line| format!(" · {path}:{line}"))
            });
        let meta = format!(
            "{}{location} · {}",
            comment.author,
            short_date(&comment.created_at)
        );
        section = section.child(entry(detail.reviews.len() + index, meta, &comment.body));
    }
    section
}
