//! Target selection and explicit review actions shared by the dock and fullscreen chat.
use super::host::TargetDiff;
use super::{AgentPanelView, AgentSessionState, Chat, ChatContext};
use creso_agents::{LocalSessionId, ProviderId};
use creso_extension_api::targets::{Phase, Status};
use creso_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    diff::DiffFile,
};
use creso_kit::{Div, ParentElement, Styled, Window, div};
use creso_ui_agents::agent_registry::{
    AgentRegistry, ChatStart,
    targets::{Offer, ReviewError, Target},
};
use creso_ui_agents::context::ReadHost as _;
use creso_ui_agents::editor::AppChats as _;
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
        let Ok((chat, executor)) = this.update_in(cx, |_, _, cx| {
            let chat = cx.update_chat_state::<AgentRegistry, _>(|reg, _| {
                reg.ensure_workspace_mut(&cwd, false)
                    .alloc_chat_id(provider)
            });
            (chat, cx.chats_ref().background_executor())
        }) else {
            return;
        };
        let repo = cwd.clone();
        let id = chat.clone();
        let result = cx
            .background_executor()
            .spawn(async move { offer.prepare(&repo, &id, &executor) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            if ws.bound_agent_cwd(cx) != cwd {
                return;
            }
            match result {
                Ok((target, updates)) => {
                    ws.start_selected_chat(
                        provider,
                        ChatStart {
                            target: Some((chat.clone(), target)),
                            ..ChatStart::default()
                        },
                        window,
                        cx,
                    );
                    updates.watch(cwd, chat, &cx.chats_ref());
                }
                Err(error) => {
                    ws.set_error(error.text());
                    cx.notify();
                }
            }
        });
    })
    .detach();
}

fn review_target(ws: &Chat, id: LocalSessionId, cx: &ChatContext<'_>) {
    let cwd = ws.bound_agent_cwd(cx);
    let Some(s) = ws.agent_session(id, cx) else {
        return;
    };
    let chat = s.chat_id.clone();
    let Some(fetch) = s
        .target
        .as_ref()
        .and_then(|t| t.fetch(cwd.clone(), chat.clone()))
    else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let review = fetch()?;
                let (files, fingerprint) = if review.patch().is_empty() {
                    (Vec::new(), 0)
                } else {
                    parse_target_diff(&review.patch()).map_err(ReviewError::Git)?
                };
                Ok((review, files, fingerprint))
            })
            .await;
        if let Err(ReviewError::Status(next)) = result {
            cx.update(|cx| {
                if let Some(current) =
                    AgentRegistry::find_local_id_by_chat_id(&cwd, &chat, &cx.chats_ref())
                {
                    AgentRegistry::target_status(&cwd, current, next, &mut cx.chats());
                }
            });
            return;
        }
        let _ = this.update(cx, |ws, cx| {
            if ws.bound_agent_cwd(cx) != cwd {
                return;
            }
            match result {
                Ok((review, files, fingerprint)) => {
                    let review = Arc::new(review);
                    let empty = review.patch().is_empty();
                    let stored =
                        AgentRegistry::with_session_mut(&cwd, id, true, &mut cx.chats(), |s| {
                            let t = s.target.as_mut()?;
                            t.review = (!empty).then(|| review.clone());
                            Some(())
                        });
                    if stored.flatten().is_none() {
                        return;
                    }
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
                Err(ReviewError::Git(err)) => ws.set_error(err),
                Err(ReviewError::Status(_)) => return,
            }
            cx.notify();
        });
    })
    .detach();
}

fn finish_target_review(ws: &Chat, id: LocalSessionId, action: Action, cx: &ChatContext<'_>) {
    let cwd = ws.bound_agent_cwd(cx);
    let Some(s) = ws.agent_session(id, cx) else {
        return;
    };
    let branch = format!("target/{}", s.chat_id);
    let Some(review) = s.target.as_ref().and_then(|t| t.review.clone()) else {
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
                    AgentRegistry::with_session_mut(&cwd, id, true, &mut cx.chats(), |s| {
                        if let Some(t) = &mut s.target
                            && t.review.as_ref().is_some_and(|r| Arc::ptr_eq(r, &review))
                        {
                            t.review = None;
                        }
                    });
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
    pub(super) fn target_bar(&self, s: &AgentSessionState, t: &Target) -> Div {
        let id = s.local_id;
        let mut row = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .items_center()
            .text_xs()
            .child(format!(
                "{} · {:?} {}",
                t.binding.name, t.status.state, t.status.message
            ));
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
                        .on_click(self.workspace_listener(move |ws, _, _, cx| {
                            AgentRegistry::ensure_session_connected(
                                &ws.bound_agent_cwd(cx),
                                id,
                                &mut cx.chats(),
                            );
                        })),
                );
            }
        }
        if t.status.state != Phase::Ended {
            row = row.child(
                Button::new("end-target")
                    .xsmall()
                    .ghost()
                    .label(tr!("agents.targets.end_target"))
                    .on_click(self.workspace_listener(move |ws, _, _, cx| {
                        AgentRegistry::target_status(
                            &ws.bound_agent_cwd(cx),
                            id,
                            Status::new(Phase::Ended, String::new()),
                            &mut cx.chats(),
                        );
                    })),
            );
        }
        if t.review.is_some() {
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
