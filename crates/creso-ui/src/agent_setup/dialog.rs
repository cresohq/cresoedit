//! The dialog that shows an agent's proposal: one checkbox per change with the current and the
//! new value in full, **Reject** and **Apply selected**. Closing it rejects the proposal.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use async_channel::bounded;
use creso_agents::creso_mcp::setup::{ChangeStatus, all_rejected};
use creso_chats_client::protocol::SetupAnswer;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::checkbox::Checkbox;
use creso_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, v_flex};
use creso_kit::{
    App, AppContext as _, AsyncApp, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use super::bridge::Target;
use super::open::{self, By, Decision, End, Open, Outcomes};
use super::proposal::{Proposal, ProposalRow, outcomes, with_refused};

/// Answer to the agent, so it stays English.
const WINDOW_CLOSED: &str = "The CresoEdit window closed.";

const LIST_MAX_HEIGHT_PX: f32 = 420.0;

struct ProposalDialog {
    proposal: Proposal,
    decision: Rc<Decision>,
}

/// Shows the proposal `id` in the target window until the user or a phone answers it, and then
/// carries the answer out. `refused` are the changes left out of the dialog, by their index in
/// the proposal; their refusal goes back with the other results.
pub(super) fn open(
    id: String,
    target: Target,
    project_root: PathBuf,
    proposal: Proposal,
    refused: BTreeMap<usize, String>,
    cx: &mut App,
) -> SetupAnswer {
    let count = proposal.rows.len();
    let (decision, end) = Decision::new();
    let view = cx.new(|_| ProposalDialog {
        proposal: proposal.clone(),
        decision: Rc::clone(&decision),
    });
    let dialog_view = view.clone();
    let opened = target.handle.update(cx, |_, window, cx| {
        let closed = Rc::clone(&decision);
        window.open_dialog(cx, move |dialog, window, _| {
            let closed = Rc::clone(&closed);
            dialog
                .centered()
                .w((window.rem_size() * 40.0).min(window.viewport_size().width * 0.94))
                .overlay_closable(false)
                .title(tr!("agents.dialog.changes_proposed_by_an_agent"))
                .on_close(move |_, _, _| {
                    closed.end(End::Reject(By::Dialog));
                })
                .child(dialog_view.clone())
        });
        window.active_dialog_id(cx)
    });
    let Ok(dialog) = opened else {
        return SetupAnswer::NoWindow;
    };
    // The window keeps the view as long as the dialog is open.
    let gone = Rc::clone(&decision);
    cx.observe_release(&view, move |_, _| {
        gone.end(End::WindowClosed);
    })
    .detach();
    drop(view);

    let (tells, decided) = bounded(1);
    let (applies, result) = bounded(1);
    let shown = SetupAnswer::Shown(open::for_phones(&id, &proposal));
    let open = Open {
        proposal,
        target: target.clone(),
        dialog,
        decision,
        decided,
        result,
    };
    open::add(id, open, cx);
    cx.spawn(async move |cx| {
        let end = end.recv().await.unwrap_or(End::WindowClosed);
        let how = match end {
            End::Apply(..) | End::Reject(_) => SetupAnswer::Decided,
            End::TakenBack => SetupAnswer::Closed,
            End::WindowClosed => SetupAnswer::Gone,
        };
        // Nobody listens when the chat manager is gone.
        let _ = tells.try_send(how);
        let result = match end {
            End::Apply(chosen, by) => apply_checked(&target, &chosen, by, project_root, cx).await,
            End::Reject(by) => {
                if by == By::Phone {
                    say(&target, tr!("agents.dialog.rejected_on_the_phone"), cx);
                }
                Ok(all_rejected(count))
            }
            End::TakenBack | End::WindowClosed => return,
        };
        let _ = applies.try_send(result.map(|outcomes| with_refused(&refused, outcomes)));
    })
    .detach();
    shown
}

fn say(target: &Target, text: &'static str, cx: &mut AsyncApp) {
    target.workspace.update(cx, |ws, cx| {
        ws.set_info(text);
        cx.notify();
    });
}

#[expect(
    clippy::future_not_send,
    reason = "awaited on the foreground executor that owns the AsyncApp"
)]
async fn apply_checked(
    target: &Target,
    proposal: &Proposal,
    by: By,
    project_root: PathBuf,
    cx: &mut AsyncApp,
) -> Outcomes {
    if by == By::Phone {
        say(target, tr!("agents.dialog.confirmed_on_the_phone"), cx);
    }
    let edits = proposal.selected();
    let workspace = target.workspace.clone();
    let task = target
        .handle
        .update(cx, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                super::apply::apply(ws, edits, project_root, window, cx)
            })
        })
        .map_err(|_| String::from(WINDOW_CLOSED))?;
    let results = task.await;
    let mut outcomes = outcomes(&proposal.checked(), &proposal.applied_notes(), &results);
    if by == By::Phone {
        proposal.explain_left_out(&mut outcomes);
    }
    let applied = outcomes
        .iter()
        .filter(|outcome| outcome.status == ChangeStatus::Applied)
        .count();
    let failed = outcomes
        .iter()
        .filter(|outcome| outcome.status == ChangeStatus::Failed)
        .count();
    workspace.update(cx, |ws, cx| {
        if failed > 0 {
            ws.set_error(tr!(
                "agents.dialog.applied_change_s_from_the_agent_2",
                applied,
                failed
            ));
        } else {
            ws.set_info(tr!(
                "agents.dialog.applied_change_s_from_the_agent",
                applied
            ));
        }
        cx.notify();
    });
    Ok(outcomes)
}

impl ProposalDialog {
    fn render_row(index: usize, row: &ProposalRow, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let change = &row.change;
        let value = |label: &'static str, text: &str| {
            v_flex()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .w_full()
                        .px_2()
                        .py_1()
                        .rounded(theme.radius)
                        .bg(theme.secondary)
                        .font_family(theme.mono_font_family.clone())
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(SharedString::from(text.to_owned())),
                )
        };
        let mut body = v_flex().pl_6().gap_1();
        if let Some(old) = &change.old {
            body = body.child(value(tr!("agents.dialog.now"), old));
        }
        body = body.child(value(
            if change.old.is_some() {
                tr!("agents.dialog.new")
            } else {
                tr!("agents.dialog.adds")
            },
            &change.new,
        ));
        if let Some(note) = &change.note {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child(SharedString::from(note.clone())),
            );
        }
        v_flex()
            .w_full()
            .gap_1()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                Checkbox::new(("agent-setup-row", index))
                    .label(SharedString::from(format!(
                        "{} · {}",
                        change.area, change.title
                    )))
                    .checked(row.checked)
                    .on_click(cx.listener(move |dialog, _: &bool, _, cx| {
                        dialog.proposal.toggle(index);
                        cx.notify();
                    })),
            )
            .child(body)
    }

    fn render_footer(&self, cx: &Context<'_, Self>) -> Div {
        let selected = self.proposal.selected_count();
        let reject = Rc::clone(&self.decision);
        let apply = Rc::clone(&self.decision);
        let view = cx.weak_entity();
        div()
            .flex()
            .justify_end()
            .gap_2()
            .pt_3()
            .child(
                Button::new("agent-setup-reject")
                    .debug_selector(|| "agent-setup-reject".into())
                    .outline()
                    .label(tr!("agents.shared.reject"))
                    .on_click(move |_, window, cx| {
                        reject.end(End::Reject(By::Dialog));
                        window.close_dialog(cx);
                    }),
            )
            .child(
                Button::new("agent-setup-apply")
                    .debug_selector(|| "agent-setup-apply".into())
                    .primary()
                    .label(tr!("agents.dialog.apply_selected", selected))
                    .disabled(selected == 0)
                    .on_click(move |_, window, cx| {
                        let chosen = view.read_with(cx, |dialog, _| dialog.proposal.clone());
                        if let Ok(chosen) = chosen {
                            apply.end(End::Apply(chosen, By::Dialog));
                        }
                        window.close_dialog(cx);
                    }),
            )
    }
}

impl Render for ProposalDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let mut header =
            v_flex()
                .gap_1()
                .pb_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(SharedString::from(tr!(
                            "agents.dialog.wants_to_change_cresoedit_only_the",
                            chat = self.proposal.chat
                        ))),
                );
        if let Some(reason) = &self.proposal.reason {
            header = header.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(SharedString::from(reason.clone())),
            );
        }
        let mut list = div()
            .id("agent-setup-list")
            .flex()
            .flex_col()
            .max_h(px(LIST_MAX_HEIGHT_PX))
            .overflow_y_scroll();
        for (index, row) in self.proposal.rows.iter().enumerate() {
            list = list.child(Self::render_row(index, row, cx));
        }
        v_flex()
            .w_full()
            .child(header)
            .child(list)
            .child(self.render_footer(cx))
    }
}
