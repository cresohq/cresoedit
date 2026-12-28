//! The dialog that shows an agent's proposal: one checkbox per change with the current and the
//! new value in full, **Reject** and **Apply selected**. Closing it rejects the proposal.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use creso_agents::creso_mcp::PROPOSAL_WAIT_SECS;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::setup::{ChangeOutcome, ChangeStatus};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::checkbox::Checkbox;
use creso_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, v_flex};
use creso_kit::{
    App, AppContext as _, AsyncApp, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use futures_util::future::{Either, select};

use super::bridge::{PendingProposals, Target};
use super::plan::Edit;
use super::proposal::{Proposal, ProposalRow, all_rejected, outcomes, with_refused};

/// Answer to the agent, so it stays English.
const WINDOW_CLOSED: &str = "The CresoEdit window closed.";

/// The answer goes back a minute before the agent's MCP bridge stops waiting.
const ANSWER_WITHIN: Duration = Duration::from_secs(PROPOSAL_WAIT_SECS.saturating_sub(60));

const LIST_MAX_HEIGHT_PX: f32 = 420.0;

type Reply = SyncSender<Result<Vec<ChangeOutcome>, String>>;

/// The rows the user applied: which ones are checked, the edits of those, and the note per
/// row for the agent.
struct Applied {
    checked: Vec<bool>,
    notes: Vec<Option<String>>,
    edits: Vec<(usize, Edit)>,
}

/// How the dialog ended: the rows to apply, or nothing (rejected or closed). The edits travel
/// with the answer, as the dialog's view is gone once it closes.
#[derive(Default)]
struct Decision {
    sender: Cell<Option<async_channel::Sender<Applied>>>,
    expired: Cell<bool>,
}

impl Decision {
    fn apply(&self, applied: Applied) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.try_send(applied);
        }
    }

    fn reject(&self) {
        drop(self.sender.take());
    }
}

struct ProposalDialog {
    proposal: Proposal,
    decision: Rc<Decision>,
}

/// Opens the dialog in the target window and answers `reply` once the user decided and the
/// checked changes ran. `refused` are the changes left out of the dialog, by their index in
/// the proposal; their refusal goes back with the other results.
pub(super) fn open(
    target: Target,
    caller: CallerIdentity,
    project_root: PathBuf,
    proposal: Proposal,
    refused: BTreeMap<usize, String>,
    reply: Reply,
    cx: &mut App,
) {
    let count = proposal.rows.len();
    let (sender, receiver) = async_channel::bounded(1);
    let decision = Rc::new(Decision {
        sender: Cell::new(Some(sender)),
        expired: Cell::new(false),
    });
    let view = cx.new(|_| ProposalDialog {
        proposal,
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
                .on_close(move |_, _, _| closed.reject())
                .child(dialog_view.clone())
        });
    });
    let reply = Answer { reply, refused };
    if opened.is_err() {
        PendingProposals::finish(&caller, cx);
        reply.try_send(Err(String::from(WINDOW_CLOSED)));
        return;
    }
    let weak = view.downgrade();
    cx.spawn(async move |cx| {
        let timer = cx.background_executor().timer(ANSWER_WITHIN);
        let answer = match select(std::pin::pin!(receiver.recv()), std::pin::pin!(timer)).await {
            Either::Left((Ok(applied), _)) => Some(applied),
            Either::Left((Err(_), _)) => None,
            Either::Right(_) => {
                decision.reject();
                decision.expired.set(true);
                let _ = weak.update(cx, |_, cx| cx.notify());
                let expired = (0..count)
                    .map(|_| {
                        ChangeOutcome::new(
                            ChangeStatus::Rejected,
                            "The user did not answer in time.",
                        )
                    })
                    .collect();
                finish(&caller, &reply, Ok(expired), cx);
                return;
            }
        };
        let Some(applied) = answer else {
            finish(&caller, &reply, Ok(all_rejected(count)), cx);
            return;
        };
        let result = apply_checked(&target, applied, project_root, cx).await;
        finish(&caller, &reply, result, cx);
    })
    .detach();
}

#[expect(
    clippy::future_not_send,
    reason = "awaited on the foreground executor that owns the AsyncApp"
)]
async fn apply_checked(
    target: &Target,
    Applied {
        checked,
        notes,
        edits,
    }: Applied,
    project_root: PathBuf,
    cx: &mut AsyncApp,
) -> Result<Vec<ChangeOutcome>, String> {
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
    let outcomes = outcomes(&checked, &notes, &results);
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

/// Where the result goes, and the refused changes to put back into it.
struct Answer {
    reply: Reply,
    refused: BTreeMap<usize, String>,
}

impl Answer {
    fn try_send(&self, result: Result<Vec<ChangeOutcome>, String>) {
        let result = result.map(|outcomes| with_refused(&self.refused, outcomes));
        let _ = self.reply.try_send(result);
    }
}

fn finish(
    caller: &CallerIdentity,
    reply: &Answer,
    result: Result<Vec<ChangeOutcome>, String>,
    cx: &AsyncApp,
) {
    reply.try_send(result);
    cx.update(|cx| PendingProposals::finish(caller, cx));
}

impl ProposalDialog {
    fn render_row(&self, index: usize, row: &ProposalRow, cx: &Context<'_, Self>) -> Div {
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
                    .disabled(self.decision.expired.get())
                    .on_click(cx.listener(move |dialog, _: &bool, _, cx| {
                        dialog.proposal.toggle(index);
                        cx.notify();
                    })),
            )
            .child(body)
    }

    fn render_footer(&self, cx: &Context<'_, Self>) -> Div {
        let mut footer = div().flex().justify_end().gap_2().pt_3();
        if self.decision.expired.get() {
            return footer.child(
                Button::new("agent-setup-close")
                    .outline()
                    .label(tr!("common.close"))
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        }
        let selected = self.proposal.selected_count();
        let reject = Rc::clone(&self.decision);
        let apply = Rc::clone(&self.decision);
        let view = cx.weak_entity();
        footer = footer
            .child(
                Button::new("agent-setup-reject")
                    .outline()
                    .label(tr!("agents.shared.reject"))
                    .on_click(move |_, window, cx| {
                        reject.reject();
                        window.close_dialog(cx);
                    }),
            )
            .child(
                Button::new("agent-setup-apply")
                    .primary()
                    .label(tr!("agents.dialog.apply_selected", selected))
                    .disabled(selected == 0)
                    .on_click(move |_, window, cx| {
                        let applied = view.read_with(cx, |dialog, _| Applied {
                            checked: dialog.proposal.checked(),
                            notes: dialog.proposal.applied_notes(),
                            edits: dialog.proposal.selected(),
                        });
                        if let Ok(applied) = applied {
                            apply.apply(applied);
                        }
                        window.close_dialog(cx);
                    }),
            );
        footer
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
        if self.decision.expired.get() {
            header = header.child(
                div()
                    .text_sm()
                    .text_color(theme.warning)
                    .child(tr!("agents.dialog.this_proposal_expired_nothing_was")),
            );
        }
        let mut list = div()
            .id("agent-setup-list")
            .flex()
            .flex_col()
            .max_h(px(LIST_MAX_HEIGHT_PX))
            .overflow_y_scroll();
        for (index, row) in self.proposal.rows.iter().enumerate() {
            list = list.child(self.render_row(index, row, cx));
        }
        v_flex()
            .w_full()
            .child(header)
            .child(list)
            .child(self.render_footer(cx))
    }
}
