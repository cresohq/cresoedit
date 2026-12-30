//! What a program on another computer may ask for: what a paired phone may, and what belongs to
//! showing a chat. Everything that is not named here is refused.

use std::path::{Component, Path};

use creso_agents::claude_mode::{
    MODE_OPTION_ID, PERMISSION_OPTION_ID, PLAN_MODE, PermissionChoice,
};
use creso_agents::{ContextAttachment, ProviderId};
use creso_chats_client::protocol::{ChatAction, Command, OwnStart};

use super::super::commands::find;
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::AgentRegistry;
use crate::context::{Cx, ReadCx};
use crate::words::ChatError;

/// Whether paired devices may see `project`: a window shows it, or it is always available. The
/// path is only compared, because looking for it may make this computer wait for another one, or
/// sign in there.
fn is_available(project: &Path, cx: &Cx<'_>) -> bool {
    let registry = cx.try_global::<AgentRegistry>();
    let runtime = registry.and_then(|registry| registry.workspaces.get(project));
    runtime.is_some_and(|runtime| runtime.listed_in_companion(cx.time()))
}

fn approvals(cx: &ReadCx<'_>) -> Result<(), ChatError> {
    let allowed = cx
        .settings()
        .is_none_or(|settings| settings.remote.allow_approvals);
    allowed.then_some(()).ok_or(ChatError::ApprovalsOff)
}

/// Whether another computer may ask for `command` now.
pub(super) fn check(command: &Command, cx: &Cx<'_>) -> Result<(), ChatError> {
    let available = |project: &Path| {
        let available = is_available(project, cx);
        available.then_some(()).ok_or(ChatError::NotAvailable)
    };
    match command {
        // It may forget a project that is not available any more.
        Command::CloseProject { .. }
        | Command::DetectClis { .. }
        | Command::LoadModels { .. }
        | Command::RefreshCredits
        | Command::RedeemCredit { .. } => Ok(()),
        Command::OpenProject { project, .. }
        | Command::RetryStore { project }
        | Command::ReadChats { project, .. }
        | Command::Transcripts { project, .. }
        | Command::Archive { project, .. }
        | Command::Restore { project, .. }
        | Command::CancelRestore { project, .. }
        | Command::DeleteArchived { project, .. }
        | Command::Pilot { project, .. } => available(project),
        Command::Chat {
            project,
            chat_id,
            action,
        } => {
            available(project)?;
            action_allowed(project, chat_id, action, cx)
        }
        Command::Start { project, chat } => {
            available(project)?;
            // A target runs on the computer whose extension prepared it.
            let here = chat.target.is_none() && chat.own == OwnStart::default();
            here.then_some(()).ok_or(ChatError::OnlyThere)
        }
        Command::ApprovalMode { project, mode } => {
            available(project)?;
            change_permission(project, PermissionChoice::Approval(*mode), cx)
        }
        Command::Routine { project, action } => {
            available(project)?;
            if action.starts_work() {
                approvals(cx)?;
            }
            if action.has_usable_request_id() {
                Ok(())
            } else {
                let problem = "The request has no usable request_id.";
                Err(ChatError::Message(problem.to_owned()))
            }
        }
        _ => Err(ChatError::OnlyThere),
    }
}

/// Raising the permissions answers permission prompts, so it needs what an approval needs.
fn change_permission(
    project: &Path,
    choice: PermissionChoice,
    cx: &ReadCx<'_>,
) -> Result<(), ChatError> {
    let now = cx
        .profiles()
        .map(|profiles| profiles.approval_mode_for_workspace(project));
    let raises = choice.grants_approvals() && now.is_none_or(|now| choice.raises_above(now));
    if raises { approvals(cx) } else { Ok(()) }
}

fn action_allowed(
    project: &Path,
    chat_id: &str,
    action: &ChatAction,
    cx: &Cx<'_>,
) -> Result<(), ChatError> {
    let chat = || -> Option<&AgentSessionState> {
        let id = find(project, chat_id, cx).ok()?;
        let registry = cx.try_global::<AgentRegistry>()?;
        registry.workspaces.get(project)?.session(id)
    };
    // A message rejects the plan that is open.
    let answers_plan = || chat().is_some_and(|chat| chat.pending_plan.is_some());
    match action {
        ChatAction::AnswerPermission { .. }
        | ChatAction::AnswerPlan { .. }
        | ChatAction::SendQueued {
            reject_plan: true, ..
        } => approvals(cx),
        ChatAction::Send { unasked: true, .. }
        | ChatAction::FolderTrusted
        | ChatAction::TargetStatus { .. }
        | ChatAction::EndTarget
        | ChatAction::BeginRewind
        | ChatAction::RewindAgent(_)
        | ChatAction::FinishRewind { .. } => Err(ChatError::OnlyThere),
        ChatAction::OwnApproval { mode } => {
            let current = chat().and_then(|chat| chat.approval);
            let choice = PermissionChoice::Approval(*mode);
            if current.is_some_and(|now| !choice.raises_above(now)) {
                Ok(())
            } else {
                approvals(cx)
            }
        }
        ChatAction::Send { attachments, .. } => {
            readable(project, attachments)?;
            if answers_plan() {
                approvals(cx)
            } else {
                Ok(())
            }
        }
        ChatAction::SendQueued { .. } | ChatAction::SendPlanned { .. } => {
            if answers_plan() {
                approvals(cx)
            } else {
                Ok(())
            }
        }
        ChatAction::EditQueued { attachments, .. }
        | ChatAction::SetAttachments { attachments }
        | ChatAction::KeepUnsent { attachments, .. } => readable(project, attachments),
        ChatAction::Rewind { prompt, .. } => prompt
            .as_ref()
            .map_or(Ok(()), |prompt| readable(project, &prompt.attachments)),
        ChatAction::SetOption {
            option_id, value, ..
        } if option_id == PERMISSION_OPTION_ID => PermissionChoice::parse(value)
            .map_or(Ok(()), |choice| change_permission(project, choice, cx)),
        ChatAction::SetOption {
            option_id, value, ..
        } if option_id == MODE_OPTION_ID => {
            let claude = chat().is_none_or(|chat| chat.provider == ProviderId::Claude);
            if claude && value != PLAN_MODE {
                approvals(cx)
            } else {
                Ok(())
            }
        }
        ChatAction::Connect
        | ChatAction::Steer { .. }
        | ChatAction::HoldQueued { .. }
        | ChatAction::RemoveQueued { .. }
        | ChatAction::ClearQueue { .. }
        | ChatAction::ResumeQueue
        | ChatAction::SettleSent { .. }
        | ChatAction::CancelPlanned { .. }
        | ChatAction::Stop
        | ChatAction::SetOption { .. }
        | ChatAction::PlanMode { .. }
        | ChatAction::SwitchAccount { .. }
        | ChatAction::SwitchProvider { .. }
        | ChatAction::UseApiKey { .. }
        | ChatAction::Rename { .. }
        | ChatAction::Mark { .. }
        | ChatAction::Delegate { .. }
        | ChatAction::BeginPaste { .. }
        | ChatAction::FinishPaste { .. }
        | ChatAction::PreviewRewind { .. }
        | ChatAction::Note { .. }
        | ChatAction::StopTask { .. }
        | ChatAction::FollowTask { .. }
        | ChatAction::StopSubagent { .. }
        | ChatAction::CancelWakeup
        | ChatAction::CancelLimitWait
        | ChatAction::ReadUsage { .. } => Ok(()),
    }
}

/// Files of the other computer come with their content. A path alone is only taken for a file of
/// the project: the agent would read any other one.
fn readable(project: &Path, attachments: &[ContextAttachment]) -> Result<(), ChatError> {
    let outside = |attachment: &ContextAttachment| {
        let path = &attachment.path;
        // `\\folder` and `C:file` are no relative paths on Windows either.
        let mut below = path.strip_prefix(project).unwrap_or(path).components();
        let inside = below.all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        let has_text = |text: &String| !text.is_empty();
        attachment.image.is_none() && !attachment.snippet.as_ref().is_some_and(has_text) && !inside
    };
    if attachments.iter().any(outside) {
        return Err(ChatError::OnlyThere);
    }
    Ok(())
}
