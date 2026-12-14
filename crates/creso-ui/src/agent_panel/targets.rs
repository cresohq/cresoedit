//! Target selection and explicit review actions shared by the dock and fullscreen chat.
use super::{AgentPanelView, AgentSessionState};
use crate::agent_registry::{
    AgentRegistry, ChatStart,
    targets::{Offer, ReviewError, Target},
};
use crate::workspace::{
    CresoWorkspace,
    pull_requests::{parse_target_diff, show_parsed_diff},
};
use creso_agents::{LocalSessionId, ProviderId};
use creso_extension_api::targets::{Phase, Status};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{BorrowAppContext, Context, Div, ParentElement, PromptLevel, Styled, Window, div};
use std::fmt::Write as _;
use std::sync::Arc;

impl AgentSessionState {
    pub(super) fn send_blocked(&self) -> bool {
        self.rewinding
            || !self.pending_image_pastes.is_empty()
            || self.target.as_ref().is_some_and(|t| t.location().is_err())
    }
}

pub(super) fn pick_target(
    ws: &CresoWorkspace,
    provider: ProviderId,
    offers: Vec<Offer>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let cwd = ws.bound_agent_cwd(cx);
    let mut detail =
        String::from("Only committed files transfer to targets. Uncommitted changes stay here.");
    let mut labels = vec!["This project"];
    for offer in &offers {
        labels.push(&offer.target.name);
        let _ = write!(
            detail,
            "\n{} — {}",
            offer.target.name, offer.target.description
        );
    }
    labels.push("Cancel");
    let answer = window.prompt(PromptLevel::Info, "Run in", Some(&detail), &labels, cx);
    cx.spawn_in(window, async move |this, cx| {
        let Ok(index) = answer.await else { return };
        if index == 0 {
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.bound_agent_cwd(cx) == cwd {
                    ws.start_selected_chat(provider, ChatStart::default(), window, cx);
                }
            });
            return;
        }
        let Some(offer) = offers.into_iter().nth(index - 1) else {
            return;
        };
        let Ok(chat) = this.update_in(cx, |_, _, cx| {
            cx.update_global::<AgentRegistry, _>(|reg, _| {
                reg.ensure_workspace_mut(&cwd, false)
                    .alloc_chat_id(provider)
            })
        }) else {
            return;
        };
        let executor = cx.background_executor().clone();
        let repo = cwd.clone();
        let id = chat.clone();
        let result = executor
            .clone()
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
                    updates.watch(cwd, chat, cx);
                }
                Err(error) => {
                    ws.set_error(error);
                    cx.notify();
                }
            }
        });
    })
    .detach();
}

fn review_target(ws: &CresoWorkspace, id: LocalSessionId, cx: &Context<'_, CresoWorkspace>) {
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
                if let Some(current) = AgentRegistry::find_local_id_by_chat_id(&cwd, &chat, cx) {
                    AgentRegistry::target_status(&cwd, current, next, cx);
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
                    let stored = AgentRegistry::with_session_mut(&cwd, id, true, cx, |s| {
                        let t = s.target.as_mut()?;
                        t.review = (!empty).then(|| review.clone());
                        Some(())
                    });
                    if stored.flatten().is_none() {
                        return;
                    }
                    if empty {
                        ws.set_info("No target changes");
                    } else {
                        show_parsed_diff(
                            ws,
                            cwd,
                            format!("Target {chat}"),
                            review.commit().into(),
                            files,
                            fingerprint,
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

fn finish_target_review(
    ws: &CresoWorkspace,
    id: LocalSessionId,
    action: Action,
    cx: &Context<'_, CresoWorkspace>,
) {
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
                        .map(|()| String::from("Applied target changes")),
                    Action::Branch => copy.branch(&branch).map(|()| format!("Created {branch}")),
                    Action::Discard => copy
                        .discard()
                        .map(|()| String::from("Discarded target review")),
                }
            })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if ws.bound_agent_cwd(cx) != cwd {
                return;
            }
            match result {
                Ok(message) => {
                    AgentRegistry::with_session_mut(&cwd, id, true, cx, |s| {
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
                    .label("Review changes")
                    .on_click(self.workspace_listener(move |ws, _, _, cx| {
                        review_target(ws, id, cx);
                    })),
            );
            if !s.hub_connected {
                row = row.child(
                    Button::new("reconnect-target")
                        .xsmall()
                        .label("Reconnect")
                        .on_click(self.workspace_listener(move |ws, _, _, cx| {
                            AgentRegistry::ensure_session_connected(
                                &ws.bound_agent_cwd(cx),
                                id,
                                cx,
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
                    .label("End target")
                    .on_click(self.workspace_listener(move |ws, _, _, cx| {
                        AgentRegistry::target_status(
                            &ws.bound_agent_cwd(cx),
                            id,
                            Status {
                                state: Phase::Ended,
                                message: String::new(),
                            },
                            cx,
                        );
                    })),
            );
        }
        if t.review.is_some() {
            for (label, action) in [
                ("Apply to working tree", Action::Apply),
                ("Create branch", Action::Branch),
                ("Discard", Action::Discard),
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
