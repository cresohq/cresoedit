//! Rendering of one workflow run: header, operations with their confirmation, jobs, and the
//! log of the selected job.

use creso_github::{RunDetail, RunJob, RunOperation};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::prelude::FluentBuilder as _;
use creso_kit::{
    AnyElement, App, ClipboardItem, Context, Div, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div,
};

use super::model::{LogPane, Notice, ShownLog, state_tone};
use super::render::run_meta;
use super::view::ActionsView;
use crate::pull_requests::model::{Loadable, Tone};
use creso_ui_shared::view_helpers::{badge, card, hint_row, muted, section_title, tone_color};

const OPERATIONS: [RunOperation; 3] = [
    RunOperation::RerunFailed,
    RunOperation::RerunAll,
    RunOperation::Cancel,
];

impl ActionsView {
    pub(super) fn render_detail(&self, cx: &Context<'_, Self>) -> AnyElement {
        let mut root = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.render_run_header(cx));
        if let Some(confirm) = &self.model.confirm {
            root = root.child(self.render_confirm(confirm.question(), cx));
        }
        match &self.model.detail {
            Loadable::Idle | Loadable::Loading => {
                root = root.child(muted(tr!("git.detail.loading_jobs"), cx));
            }
            Loadable::Failed(err) => {
                root = root.child(hint_row(
                    LucideIcon::CircleAlert,
                    tr!("git.detail.could_not_load_the_run", err),
                    cx,
                ));
            }
            Loadable::Ready(detail) => {
                root = root.child(self.render_jobs(detail, cx));
                if let Some(log) = &self.model.log {
                    root = root.child(Self::render_log(log, cx));
                }
            }
        }
        root.into_any_element()
    }

    fn render_run_header(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut header = div().flex().flex_col().gap_1p5();
        let Some(run) = self.model.selected_run() else {
            return header;
        };
        let url = run.url.clone();
        let mut bar = div().flex().flex_row().flex_wrap().items_center().gap_1p5();
        for operation in OPERATIONS {
            if !operation.is_eligible(run) {
                continue;
            }
            let danger = operation == RunOperation::Cancel;
            bar = bar.child(
                Button::new(SharedString::from(format!("actions-op-{operation:?}")))
                    .xsmall()
                    .when(danger, ButtonVariants::danger)
                    .when(!danger, Button::outline)
                    .label(creso_i18n::library_text(operation.label()))
                    .disabled(!self.model.can_request(operation) || self.model.confirm.is_some())
                    .on_click(cx.listener(move |view, _, _, cx| view.request(operation, cx))),
            );
        }
        if let Some(busy) = self.model.busy {
            bar = bar.child(muted(busy, cx));
        }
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
                            .child(format!(
                                "{} #{} · {}",
                                run.workflow_name, run.number, run.title
                            )),
                    )
                    .child(badge(
                        creso_i18n::library_text(run.state_label()),
                        state_tone(run.status, run.conclusion),
                        cx,
                    ))
                    .child(
                        Button::new("actions-open-web")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
                            .label("GitHub")
                            .tooltip(tr!("git.detail.open_the_run_on_github"))
                            .disabled(url.is_empty())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(run_meta(run)),
            )
            .child(bar);
        if let Some(notice) = &self.model.notice {
            header = header.child(render_notice(notice, cx));
        }
        header
    }

    /// The question naming repository and target, with explicit confirm and cancel buttons.
    pub(super) fn render_confirm(&self, question: String, cx: &Context<'_, Self>) -> Div {
        card(cx)
            .gap_2()
            .p_3()
            .border_color(tone_color(Tone::Warning, cx))
            .child(div().text_sm().child(question))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        Button::new("actions-confirm")
                            .small()
                            .primary()
                            .label(tr!("git.shared.confirm"))
                            .disabled(self.model.busy.is_some())
                            .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
                    )
                    .child(
                        Button::new("actions-confirm-dismiss")
                            .small()
                            .ghost()
                            .label(tr!("common.dismiss"))
                            .on_click(cx.listener(|view, _, _, cx| view.cancel_confirm(cx))),
                    ),
            )
    }

    fn render_jobs(&self, detail: &RunDetail, cx: &Context<'_, Self>) -> Div {
        let mut section = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(section_title(tr!("git.detail.jobs"), cx));
        if detail.jobs.is_empty() {
            return section.child(muted(tr!("git.detail.this_run_has_no_jobs"), cx));
        }
        let open = self.model.log.as_ref().map(|log| log.job_id);
        for (index, job) in detail.jobs.iter().enumerate() {
            section = section.child(Self::render_job(index, job, open == Some(job.id), cx));
        }
        section
    }

    fn render_job(
        index: usize,
        job: &RunJob,
        open: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let failed: Vec<&str> = job.failed_steps().collect();
        let job_for_click = job.clone();
        card(cx)
            .id(("actions-job", index))
            .cursor_pointer()
            .when(open, |row| row.border_color(theme.primary))
            .hover(|style| style.bg(theme.list_hover))
            .on_click(cx.listener(move |view, _, _, cx| view.open_job_log(&job_for_click, cx)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(job.name.clone()),
                    )
                    .child(badge(
                        creso_i18n::library_text(job.state_label()),
                        state_tone(job.status, job.conclusion),
                        cx,
                    )),
            )
            .when(!failed.is_empty(), |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(tone_color(Tone::Danger, cx))
                        .child(tr!("git.detail.failed_step", failed = failed.join(", "))),
                )
            })
    }

    fn render_log(log: &LogPane, cx: &Context<'_, Self>) -> Div {
        let scope = if log.failed_only {
            tr!("git.detail.failed_steps")
        } else {
            tr!("git.detail.whole_job")
        };
        let toggle = if log.failed_only {
            tr!("git.detail.show_whole_job")
        } else {
            tr!("git.detail.show_failed_steps_only")
        };
        let mut bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .child(section_title(
                tr!("git.detail.log", job_name = log.job_name, scope),
                cx,
            ))
            .child(div().flex_1())
            .child(
                Button::new("actions-log-scope")
                    .xsmall()
                    .ghost()
                    .label(toggle)
                    .disabled(log.content.is_loading())
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_log_scope(cx))),
            );
        if let Some(content) = log.content.ready() {
            let text = content.text.clone();
            bar = bar.child(
                Button::new("actions-log-copy")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Copy).xsmall())
                    .label(tr!("common.copy"))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                    }),
            );
        }
        bar = bar.child(
            Button::new("actions-log-close")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::X).xsmall())
                .tooltip(tr!("git.detail.close_the_log"))
                .on_click(cx.listener(|view, _, _, cx| view.close_log(cx))),
        );
        let body: AnyElement = match &log.content {
            Loadable::Idle | Loadable::Loading => {
                muted(tr!("git.detail.loading_the_log"), cx).into_any_element()
            }
            Loadable::Failed(err) => {
                hint_row(LucideIcon::CircleAlert, err.clone(), cx).into_any_element()
            }
            Loadable::Ready(content) => log_text(content, cx).into_any_element(),
        };
        div().flex().flex_col().gap_1p5().child(bar).child(body)
    }
}

/// The capped log in a monospace block, with a note when older lines were dropped.
fn log_text(log: &ShownLog, cx: &App) -> Div {
    let theme = cx.theme();
    if log.lines == 0 {
        return div().child(muted(tr!("git.detail.this_job_printed_no_log_output"), cx));
    }
    div()
        .flex()
        .flex_col()
        .gap_1()
        .when(log.truncated, |root| {
            root.child(muted(
                tr!(
                    "git.detail.showing_the_last_lines_open_the",
                    lines = log.lines
                ),
                cx,
            ))
        })
        .child(
            card(cx)
                .bg(theme.secondary)
                .font_family(theme.mono_font_family.clone())
                .text_xs()
                .child(SharedString::from(log.text.clone())),
        )
}

/// Result line of the last operation, with a Copy button.
pub(super) fn render_notice(notice: &Notice, cx: &App) -> Div {
    let tone = if notice.ok {
        Tone::Success
    } else {
        Tone::Danger
    };
    let text = notice.text.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(tone_color(tone, cx))
                .child(notice.text.clone()),
        )
        .child(
            Button::new("actions-notice-copy")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Copy).xsmall())
                .label(tr!("common.copy"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }),
        )
}
