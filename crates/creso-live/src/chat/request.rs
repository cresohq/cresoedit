//! What the agent of the chat asks the user, and passing on a spoken answer.

use creso_agents::PermissionOptionKind;
use creso_remote::{ChatDetailDto, LiveAnswer, LiveRequest, RemoteBridge, RemoteCommand};

use crate::risk::{AnswerBy, answer_by, option_of};

/// Longest detail of a request sent to the phone, in characters.
const LONGEST_DETAIL: usize = 2000;

/// The request a chat waits with, and how it may be answered.
pub(super) fn waiting_request(
    bridge: &RemoteBridge,
    workspace_id: &str,
    chat: ChatDetailDto,
    id: String,
) -> Option<LiveRequest> {
    let mut workspaces = bridge.list_workspaces().into_iter();
    let workspace = workspaces.find(|workspace| workspace.id == workspace_id)?;
    let allowed = bridge.allow_approvals();
    let mut request = LiveRequest {
        id,
        workspace_id: workspace_id.to_owned(),
        chat_id: chat.summary.chat_id.clone(),
        request_id: String::new(),
        project: workspace.name,
        chat: chat.summary.title,
        plan: false,
        command: false,
        title: String::new(),
        detail: String::new(),
        answer: if allowed {
            LiveAnswer::Tap
        } else {
            LiveAnswer::Computer
        },
        allow_option: None,
        reject_option: None,
    };
    let mut by_voice;
    if let Some(permission) = chat.pending_permission {
        let by = answer_by(&permission, std::path::Path::new(&workspace.path));
        let option = |kind| option_of(&permission, kind).map(ToOwned::to_owned);
        by_voice = by == AnswerBy::Voice;
        request.allow_option = option(PermissionOptionKind::AllowOnce);
        request.reject_option = option(PermissionOptionKind::RejectOnce);
        request.command = permission.command.is_some();
        request.detail = permission.command.unwrap_or_else(|| {
            permission.file_path.map_or(permission.detail, |path| {
                path.to_string_lossy().into_owned()
            })
        });
        request.title = permission.title;
        request.request_id = permission.request_id;
    } else {
        let plan = chat.pending_plan?;
        let title = plan.name.filter(|name| !name.trim().is_empty());
        let overview = plan.overview.filter(|text| !text.trim().is_empty());
        request.plan = true;
        // Without a word about what the plan is, nobody can say yes to it.
        by_voice = title.is_some() || overview.is_some();
        request.title = title.unwrap_or_else(|| String::from("Plan"));
        request.detail = overview.unwrap_or_default();
        request.request_id = plan.request_id;
    }
    if request.detail.chars().count() > LONGEST_DETAIL {
        request.detail = request.detail.chars().take(LONGEST_DETAIL).collect();
        request.detail.push('…');
        // Nobody can allow what is not shown in full. The plan can be opened on the phone.
        if !request.plan {
            by_voice = false;
            request.answer = LiveAnswer::Computer;
        }
    }
    if allowed && by_voice {
        request.answer = LiveAnswer::Voice;
    }
    Some(request)
}

/// Passes on a spoken answer, but only when exactly this request still waits and may still be
/// answered by voice.
pub(crate) fn answer(
    bridge: &RemoteBridge,
    asked: &LiveRequest,
    accepted: bool,
) -> Option<async_channel::Receiver<Result<(), String>>> {
    let current = bridge
        .active_chat_detail(&asked.workspace_id, &asked.chat_id)
        .and_then(|chat| waiting_request(bridge, &asked.workspace_id, chat, asked.id.clone()));
    if asked.answer != LiveAnswer::Voice || current.as_ref() != Some(asked) {
        return None;
    }
    let LiveRequest {
        workspace_id,
        chat_id,
        request_id,
        plan,
        allow_option,
        reject_option,
        ..
    } = asked.clone();
    let (reply, result) = creso_remote::RespondReply::new();
    let command = if plan {
        RemoteCommand::RespondPlan {
            workspace_id,
            chat_id,
            request_id,
            accepted,
            reason: None,
            reply: Some(reply),
        }
    } else {
        let option_id = if accepted {
            allow_option?
        } else {
            // An empty option rejects as well.
            reject_option.unwrap_or_default()
        };
        RemoteCommand::RespondPermission {
            workspace_id,
            chat_id,
            request_id,
            option_id,
            reply: Some(reply),
        }
    };
    bridge.send_command(command).ok().map(|()| result)
}
