//! Rejecting a plan and telling the agent why, as one step.
//!
//! The reason is first saved as a waiting message, and only then the plan is rejected. So neither a
//! crash nor a full disk loses it silently: until the agent has it, it waits in the queue.

use std::path::Path;

use creso_agents::LocalSessionId;
use creso_chats_client::store::StoreError;

use super::{AgentRegistry, normalize_workspace_path};
use crate::agent_panel::AgentSessionState;
use crate::agent_panel::state::{PlanHandoff, RejectedPlan};
use crate::context::Cx;
use crate::words::ChatError;

/// Hears whether the plan was rejected and the agent gets the reason.
pub(super) type Answered = Box<dyn FnOnce(Result<(), ChatError>)>;

/// A rejection whose reason is being saved.
pub(super) struct PlanRejection {
    local_id: LocalSessionId,
    rejected: RejectedPlan,
    /// The waiting message with the reason.
    prompt: u64,
    answered: Vec<Answered>,
}

/// How the agent learns the reason.
enum Way {
    /// With the rejection, inside the running turn.
    WithAnswer,
    /// As the next message, after a rejection that has no room for it.
    NextMessage,
    /// As the next message, after this option of a permission request.
    NextMessageAfter(String),
}

impl AgentRegistry {
    /// Rejects the plan `request_id` and passes `reason` on. A phone that got no answer asks again:
    /// the same rejection is carried out once.
    pub(super) fn reject_plan_with_reason(
        cwd: &Path,
        local_id: LocalSessionId,
        request_id: String,
        reason: &str,
        answered: Answered,
        cx: &mut Cx<'_>,
    ) {
        let cwd = normalize_workspace_path(cwd);
        let rejected = RejectedPlan {
            request_id,
            reason: reason.trim().to_owned(),
        };
        let running = cx.update_global::<Self, _>(|registry, _| {
            let mut running = registry.plan_rejections.iter_mut();
            let running = running.find(|other| {
                other.local_id == local_id && other.rejected.request_id == rejected.request_id
            });
            match running {
                Some(running) if running.rejected == rejected => {
                    running.answered.push(answered);
                    None
                }
                Some(_) => Some((true, answered)),
                None => Some((false, answered)),
            }
        });
        let Some((by_another, answered)) = running else {
            return;
        };
        let session = cx.global::<Self>().workspaces.get(&cwd);
        let Some(session) = session.and_then(|runtime| runtime.session(local_id)) else {
            return answered(Err(ChatError::ChatNotOpen));
        };
        if by_another || way(session, &rejected.request_id).is_none() {
            let repeated = !by_another && session.rejected_plan.as_ref() == Some(&rejected);
            return answered(if repeated {
                Ok(())
            } else {
                Err(ChatError::AlreadyAnswered)
            });
        }
        let queued = Self::change_queue(&cwd, local_id, cx, |session| {
            let reason = rejected.reason.clone();
            session.prompt_queue.enqueue_front(reason, Vec::new())
        });
        let Some(prompt) = queued else {
            return answered(Err(ChatError::ChatNotOpen));
        };
        cx.update_global::<Self, _>(|registry, _| {
            registry.plan_rejections.push(PlanRejection {
                local_id,
                rejected,
                prompt,
                answered: vec![answered],
            });
        });
        let saved = Self::chats_saved(&cwd, cx);
        cx.spawn(async move |cx| {
            let saved = saved.await;
            cx.update(|cx| Self::reject_saved(&cwd, local_id, prompt, saved, cx));
        })
        .detach();
    }

    /// Rejects the plan now that the message `prompt` with the reason is saved.
    fn reject_saved(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: u64,
        saved: Result<(), StoreError>,
        cx: &mut Cx<'_>,
    ) {
        let rejection = cx.update_global::<Self, _>(|registry, _| {
            let mut all = registry.plan_rejections.iter();
            let at = all.position(|one| one.local_id == local_id && one.prompt == prompt)?;
            Some(registry.plan_rejections.swap_remove(at))
        });
        let Some(PlanRejection {
            rejected, answered, ..
        }) = rejection
        else {
            return;
        };
        let result = saved
            .map_err(ChatError::NotSaved)
            .and_then(|()| Self::reject_now(cwd, local_id, prompt, &rejected, cx));
        if result.is_err() {
            // The phone still has the text: here it would go out a second time.
            Self::remove_queued_prompt(cwd, local_id, prompt, cx);
        } else {
            Self::with_session_mut(cwd, local_id, cx, |session| {
                session.rejected_plan = Some(rejected);
            });
        }
        for answered in answered {
            answered(result.clone());
        }
    }

    fn reject_now(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: u64,
        rejected: &RejectedPlan,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let request_id = &rejected.request_id;
        let found = Self::with_session_mut(cwd, local_id, cx, |session| {
            let mut queue = session.prompt_queue.iter();
            let waits = queue.any(|item| item.id == prompt);
            (waits, way(session, request_id))
        });
        let (waits, way) = found.ok_or(ChatError::ChatNotOpen)?;
        let way = match way {
            Some(way) if waits => way,
            // The turn ended by itself meanwhile, and the reason went out after it.
            None if !waits => return Ok(()),
            _ => return Err(ChatError::AlreadyAnswered),
        };
        if !matches!(way, Way::WithAnswer) {
            // It goes out also when the rejection ends the turn as cancelled.
            Self::with_session_mut(cwd, local_id, cx, |session| {
                session.send_now.get_or_insert(prompt);
            });
        }
        match way {
            Way::WithAnswer => {
                let reason = Some(rejected.reason.clone());
                Self::respond_plan(cwd, local_id, request_id, false, reason, cx)?;
                Self::change_queue(cwd, local_id, cx, |session| {
                    if let Some(reason) = session.prompt_queue.remove(prompt) {
                        session.push_steered_message(reason);
                    }
                });
                Ok(())
            }
            Way::NextMessage => {
                let answered = Self::respond_plan(cwd, local_id, request_id, false, None, cx);
                let waits = Self::with_session_mut(cwd, local_id, cx, |session| {
                    session.prompt_queue.iter().any(|item| item.id == prompt)
                });
                // Once it is on its way, the chat itself says when it does not arrive.
                if waits == Some(true) {
                    answered
                } else {
                    Ok(())
                }
            }
            Way::NextMessageAfter(option) => {
                Self::respond_permission(cwd, local_id, request_id.clone(), option, cx)
            }
        }
    }
}

/// How a rejection of the plan `request_id` passes a reason on, or `None` when the chat does not
/// wait for such an answer.
fn way(session: &AgentSessionState, request_id: &str) -> Option<Way> {
    if session.open_plan() == Some(request_id) {
        // The turn that would read the answer may be over, or about to be.
        let ended =
            session.turn_stopped || session.plan_handoff == PlanHandoff::TurnEndedWhilePending;
        return Some(if ended {
            Way::NextMessage
        } else {
            Way::WithAnswer
        });
    }
    let option = session.plan_permission_rejection(request_id)?;
    Some(Way::NextMessageAfter(option.to_owned()))
}
