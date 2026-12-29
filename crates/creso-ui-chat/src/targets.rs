//! Target selection and explicit review actions shared by the dock and fullscreen chat.
use super::host::TargetDiff;
use super::{AgentPanelView, Chat, ChatContext, ChatCopy};
use creso_agents::ProviderId;
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{ChatAction, StartChat};
use creso_chats_client::target::TargetInfo;
use creso_extension_api::targets::Phase;
use creso_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    diff::DiffFile,
};
use creso_kit::{AsyncApp, Div, ParentElement, Styled, Window, div};
use creso_ui_agents::targets::{self, Offer};
use creso_ui_git::git_panel::live_diff_content_fingerprint;
use std::sync::Arc;

fn parse_target_diff(patch: &str) -> Result<(Vec<DiffFile>, u64), String> {
    let files = DiffFile::parse(patch).map_err(|e| e.to_string())?;
    if files.is_empty() && !patch.is_empty() {
        return Err(tr!("git.pull_requests.cannot_display_this_patch").into());
    }
    Ok((files, live_diff_content_fingerprint(patch)))
}

pub(super) fn pick_target(
    ws: &Chat,
    provider: ProviderId,
    offers: Vec<Offer>,
    window: &mut Window,
    cx: &mut ChatContext<'_>,
) {
    let cwd = ws.bound_agent_cwd(cx);
    let mut dialog = creso_ui_shared::confirm_dialog::ConfirmDialog::new(
        "run-in-target",
        tr!("agents.targets.run_in"),
    )
    .detail(tr!("agents.targets.only_committed_files_transfer_to"))
    .option(
        tr!("agents.targets.this_project"),
        tr!("agents.targets.run_the_chat_in_this_checkout"),
    );
    for offer in &offers {
        dialog = dialog.option(offer.target.name.clone(), offer.target.description.clone());
    }
    let answer = dialog.secondary(tr!("common.cancel")).open(window, cx);
    cx.spawn_in(window, async move |this, cx| {
        let Some(index) = answer.await else { return };
        if index == 0 {
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.bound_agent_cwd(cx) == cwd {
                    super::conversation::start_empty_chat(ws, provider, window, cx);
                }
            });
            return;
        }
        let Some(offer) = offers.into_iter().nth(index - 1) else {
            return;
        };
        let project = cwd.clone();
        let Ok(prepared) = this.update_in(cx, |_, _, cx| {
            targets::prepare(project, provider, offer, cx)
        }) else {
            return;
        };
        let prepared = prepared.await;
        AsyncApp::update(cx, |cx| {
            let shown = this.update_in(cx, |ws, window, cx| {
                if ws.bound_agent_cwd(cx) != cwd {
                    return false;
                }
                match &prepared {
                    Ok(target) => {
                        let mut start = StartChat::new(provider);
                        start.target = Some(target.clone());
                        ws.start_selected_chat(start, window, cx, |_, _, _, _| {});
                    }
                    Err(error) => {
                        ws.set_error(error.text());
                        cx.notify();
                    }
                }
                true
            });
            if let (Ok(target), Ok(false) | Err(_)) = (&prepared, shown) {
                targets::give_up(&target.chat_id, cx);
            }
        });
    })
    .detach();
}

fn review_target(ws: &Chat, id: ChatKey, cx: &ChatContext<'_>) {
    let cwd = ws.bound_agent_cwd(cx);
    let Some(s) = ws.agent_session(id, cx) else {
        return;
    };
    let chat = s.chat_id.clone();
    let Some(review) = targets::review(cwd.clone(), chat.clone(), cx) else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let result = match review.await {
            Ok(review) => {
                let read = async move {
                    let (files, fingerprint) = if review.patch().is_empty() {
                        (Vec::new(), 0)
                    } else {
                        parse_target_diff(&review.patch()).map_err(Some)?
                    };
                    Ok((review, files, fingerprint))
                };
                cx.background_executor().spawn(read).await
            }
            Err(error) => Err(error),
        };
        let _ = this.update(cx, |ws, cx| {
            if ws.bound_agent_cwd(cx) != cwd {
                return;
            }
            match result {
                Ok((review, files, fingerprint)) => {
                    let review = Arc::new(review);
                    let empty = review.patch().is_empty();
                    let shown = (!empty).then(|| review.clone());
                    if ws
                        .agent_session(id, cx)
                        .is_none_or(|chat| chat.target.is_none())
                    {
                        return;
                    }
                    targets::show_review(cwd.clone(), chat.clone(), shown, cx);
                    if empty {
                        ws.set_info(tr!("agents.targets.no_target_changes"));
                    } else {
                        ws.show_target_diff(
                            TargetDiff {
                                project: cwd,
                                title: tr!("agents.targets.target", chat),
                                revision: review.commit().into(),
                                files,
                                fingerprint,
                            },
                            cx,
                        );
                    }
                }
                Err(Some(error)) => ws.set_error(error),
                Err(None) => return,
            }
            cx.notify();
        });
    })
    .detach();
}

fn finish_target_review(ws: &Chat, id: ChatKey, action: Action, cx: &ChatContext<'_>) {
    let cwd = ws.bound_agent_cwd(cx);
    let Some(s) = ws.agent_session(id, cx) else {
        return;
    };
    let branch = format!("target/{}", s.chat_id);
    let Some(review) = targets::open_review(&cwd, &s.chat_id, cx) else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let copy = review.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                match action {
                    Action::Apply => copy
                        .apply()
                        .map(|()| String::from(tr!("agents.targets.applied"))),
                    Action::Branch => copy
                        .branch(&branch)
                        .map(|()| tr!("agents.targets.created", branch)),
                    Action::Discard => copy
                        .discard()
                        .map(|()| String::from(tr!("agents.targets.discarded_target_review"))),
                }
            })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if ws.bound_agent_cwd(cx) != cwd {
                return;
            }
            match result {
                Ok(message) => {
                    targets::finish_review(&review, cx);
                    ws.set_info(message);
                }
                Err(err) => ws.set_error(err.to_string()),
            }
            cx.notify();
        });
    })
    .detach();
}

#[derive(Clone, Copy)]
enum Action {
    Apply,
    Branch,
    Discard,
}

impl AgentPanelView {
    pub(super) fn target_bar(&self, s: &ChatCopy, t: &TargetInfo, review: bool) -> Div {
        let id = s.chat_key;
        let mut row = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .items_center()
            .text_xs()
            .child(format!("{} · {:?} {}", t.binding.name, t.state, t.message));
        if t.location().is_ok() {
            row = row.child(
                Button::new("review-target")
                    .xsmall()
                    .label(tr!("agents.targets.review_changes"))
                    .on_click(self.workspace_listener(move |ws, _, _, cx| {
                        review_target(ws, id, cx);
                    })),
            );
            if !s.hub_connected {
                row = row.child(
                    Button::new("reconnect-target")
                        .xsmall()
                        .label(tr!("agents.targets.reconnect"))
                        .on_click(self.workspace_listener(move |_, _, _, cx| {
                            cx.act_or_say(id, ChatAction::Connect);
                        })),
                );
            }
        }
        if t.state != Phase::Ended {
            row = row.child(
                Button::new("end-target")
                    .xsmall()
                    .ghost()
                    .label(tr!("agents.targets.end_target"))
                    .on_click(self.workspace_listener(move |_, _, _, cx| {
                        cx.act_or_say(id, ChatAction::EndTarget);
                    })),
            );
        }
        if review {
            for (label, action) in [
                (tr!("agents.targets.apply_to_working_tree"), Action::Apply),
                (tr!("agents.targets.create_branch"), Action::Branch),
                (tr!("common.discard"), Action::Discard),
            ] {
                row = row.child(Button::new(label).xsmall().label(label).on_click(
                    self.workspace_listener(move |ws, _, _, cx| {
                        finish_target_review(ws, id, action, cx);
                    }),
                ));
            }
        }
        row
    }
}
