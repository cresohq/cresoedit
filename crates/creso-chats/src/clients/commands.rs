//! Carrying out what a client asks for.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use creso_agents::{AccountLogin, LocalSessionId};
use creso_chats_client::protocol::{Answer, Command, Env, ImportCommand, StartChat, Transcript};
use creso_chats_client::remote::RemoteChanges;
use creso_chats_client::store::StoreError;
use creso_pilot::{LimitKey, PilotThinking};
use creso_remote::GitOverviewDto;

use super::{Asker, ClientId, Clients, actions, client, computers, late, schedule};
use crate::agent_panel::account_menu::StoredApiKeyStatus;
use crate::agent_registry::{AgentRegistry, ChatStart, SharedCliState, normalize_workspace_path};
use crate::context::{Cx, Holds, Task};
use crate::editors::ReadTerminals as _;
use crate::history;
use crate::model_catalog::ModelCatalog;
use crate::phone::Phone;
use crate::reset_credits::ResetCreditStore;
use crate::words::ChatError;

/// `None`: the answer comes later.
pub(super) type Now = Option<Result<Answer, ChatError>>;

#[expect(
    clippy::unnecessary_wraps,
    reason = "the answer of a command that is done now"
)]
pub(super) const fn done() -> Now {
    Some(Ok(Answer::Nothing))
}

pub(super) fn run(asker: Asker, command: Command, cx: &mut Cx<'_>) {
    if let Some(result) = start(asker, command, cx) {
        asker.answer(result, cx);
    }
}

/// The id a window of a client has in the registry: windows of two clients never share one.
pub(super) const fn viewer_id(client: ClientId, viewer: u64) -> u64 {
    let client = client.0.wrapping_sub(1);
    viewer.wrapping_add(client.wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// The session of an open chat.
pub(super) fn find(
    project: &Path,
    chat_id: &str,
    cx: &Cx<'_>,
) -> Result<LocalSessionId, ChatError> {
    let registry = cx.try_global::<AgentRegistry>();
    let registry = registry.ok_or(ChatError::RegistryUnavailable)?;
    let runtime = registry.workspaces.get(project);
    let session = runtime.and_then(|runtime| runtime.session_by_chat_id(chat_id));
    session
        .map(|chat| chat.local_id)
        .ok_or(ChatError::ChatNotOpen)
}

/// The overview of a window lists the chats of `projects` from now on, and of no other project.
fn list_projects(id: ClientId, viewer: u64, projects: &[PathBuf], cx: &mut Cx<'_>) {
    let listed = projects.iter().map(|path| normalize_workspace_path(path));
    let listed: BTreeSet<PathBuf> = listed.collect();
    let Some(client) = client(id, cx) else {
        return;
    };
    let before = if listed.is_empty() {
        client.lists.remove(&viewer)
    } else {
        client.lists.insert(viewer, listed.clone())
    };
    let before = before.unwrap_or_default();
    let viewer = viewer_id(id, viewer);
    for project in listed.difference(&before) {
        AgentRegistry::list_project(project, viewer, cx);
    }
    for project in before.difference(&listed) {
        AgentRegistry::unlist_project(project, viewer, cx);
    }
}

#[expect(clippy::too_many_lines, reason = "one arm per command")]
fn start(asker: Asker, command: Command, cx: &mut Cx<'_>) -> Now {
    match command {
        Command::OpenProject { project, viewer } => {
            let project = normalize_workspace_path(&project);
            if let Some(client) = client(asker.client, cx) {
                client.open.insert((project.clone(), viewer));
            }
            cx.project_shown(&project);
            if !cx
                .try_global::<Clients>()
                .is_some_and(|c| c.is_terminal(asker.client))
            {
                history::hand_to_editor(asker.client, &project, cx);
            }
            AgentRegistry::attach_window(&project, viewer_id(asker.client, viewer), cx);
        }
        Command::CloseProject { project, viewer } => {
            let project = normalize_workspace_path(&project);
            AgentRegistry::detach_window(&project, viewer_id(asker.client, viewer), cx);
            if let Some(client) = client(asker.client, cx) {
                client.open.remove(&(project.clone(), viewer));
                // Another window of the client may still show a chat of the project.
                if !client.open.iter().any(|(open, _)| *open == project) {
                    client.reads.remove(&project);
                }
                if client.open.is_empty() {
                    client.closed_last = Some(project);
                }
            }
            late::end_closed_once(asker.client, cx);
        }
        Command::ListProjects { projects, viewer } => {
            list_projects(asker.client, viewer, &projects, cx);
        }
        Command::RetryStore { project } => {
            AgentRegistry::retry_store(&normalize_workspace_path(&project), cx);
        }
        Command::ReadChats { project, chats } => {
            if let Some(client) = client(asker.client, cx) {
                if chats.is_empty() {
                    client.reads.remove(&project);
                } else {
                    client.reads.insert(project, chats);
                }
                schedule(cx);
            }
        }
        Command::Transcripts { project, chats } => {
            return Some(Ok(Answer::Transcripts(transcripts(&project, &chats, cx))));
        }
        Command::Chat {
            project,
            chat_id,
            action,
        } => return actions::run(asker, &project, &chat_id, action, cx),
        Command::Start { project, chat } => return Some(start_chat(asker, &project, chat, cx)),
        Command::LastUsed { project } => {
            let used = AgentRegistry::last_used(&normalize_workspace_path(&project), cx);
            return Some(Ok(Answer::Used(used)));
        }
        Command::ReserveId { project, provider } => {
            let id = AgentRegistry::reserve_chat_id(&project, provider, cx);
            return Some(Ok(Answer::Chat(id)));
        }
        Command::Archive {
            project,
            chats,
            unused_only,
        } => {
            let chats = chats.iter().filter_map(|id| find(&project, id, cx).ok());
            let chats: Vec<_> = chats
                .filter(|id| {
                    !unused_only
                        || actions::session(&project, *id, cx).is_some_and(|chat| {
                            chat.messages.is_empty() && !chat.has_waiting_content()
                        })
                })
                .collect();
            let titles = AgentRegistry::archive_sessions(&project, &chats, cx);
            return Some(Ok(Answer::Titles(titles)));
        }
        Command::Restore { project, chat_id } => {
            AgentRegistry::restore_archived_chat(&project, &chat_id, cx, move |result, cx| {
                asker.answer(result.map(Answer::Chat), cx);
            });
            return None;
        }
        Command::CancelRestore { project, chat_id } => {
            AgentRegistry::cancel_archive_restore(&project, &chat_id, cx);
        }
        Command::DeleteArchived { project, chats } => {
            let count = AgentRegistry::delete_archived_chats(&project, &chats, cx);
            return Some(Ok(Answer::Count(count)));
        }
        Command::AskOnce {
            project,
            viewer,
            request,
        } => {
            let viewer = viewer_id(asker.client, viewer);
            match AgentRegistry::spawn_ephemeral_session(&project, viewer, request, cx) {
                Ok(session) => late::answers_once(asker, session, cx),
                Err(error) => return Some(Err(error)),
            }
            return None;
        }
        Command::DropOnce { request } => late::drop_once(asker.client, request, cx),
        Command::StartUnattended(chat) => {
            let started = AgentRegistry::create_unattended_chat(chat, cx);
            return Some(started.map(|chat| Answer::Chat(chat.chat_id)));
        }
        Command::ContinueUnattended {
            project,
            chat_id,
            provider,
            profile_id,
            model,
            initial_config,
            prompt,
            env,
        } => {
            let continued = AgentRegistry::continue_unattended_chat(
                &crate::agent_registry::unattended::UnattendedContinue {
                    project: &project,
                    chat_id: &chat_id,
                    provider,
                    profile_id: profile_id.as_deref(),
                    model: model.as_deref(),
                    initial_config,
                    prompt: &prompt,
                    env: &env.0,
                },
                cx,
            );
            return Some(continued.map(|()| Answer::Nothing));
        }
        Command::StopUnattended { project, chat_id } => {
            late::unwatch_turn(&project, &chat_id, cx);
            AgentRegistry::stop_automation(&project, &chat_id, cx);
        }
        Command::WatchTurn {
            project,
            chat_id,
            own_limits,
        } => {
            if let Err(error) = find(&project, &chat_id, cx) {
                return Some(Err(error));
            }
            late::watch_turn(asker, &project, &chat_id, own_limits, cx);
            return None;
        }
        Command::UnwatchTurn { project, chat_id } => {
            late::unwatch_turn(&project, &chat_id, cx);
        }
        Command::PilotWaits { project, accounts } => {
            let waits = accounts.into_iter().map(|(provider, profile_id)| LimitKey {
                provider,
                profile_id,
            });
            AgentRegistry::set_pilot_limit_waits(&project, waits.collect(), cx);
        }
        Command::StopWork => AgentRegistry::stop_all_work(cx),
        Command::CancelLimitWaits => AgentRegistry::cancel_all_usage_limit_continues(cx),
        command => return start_for_projects(asker, command, cx),
    }
    done()
}

/// Commands about whole projects, and what agents ask besides their work.
fn start_for_projects(asker: Asker, command: Command, cx: &mut Cx<'_>) -> Now {
    match command {
        Command::Unload { projects } => {
            if !projects
                .iter()
                .all(|project| AgentRegistry::can_unload(project, cx))
            {
                return Some(Err(ChatError::ProjectBusy));
            }
            let pins = projects
                .iter()
                .filter_map(|project| {
                    Some((project.clone(), AgentRegistry::loaded_pin(project, cx)?))
                })
                .collect();
            let saved: Vec<_> = projects
                .iter()
                .map(|project| AgentRegistry::unload_workspace(project, cx))
                .collect();
            cx.spawn(async move |cx| {
                let mut error = None;
                for saved in saved {
                    error = saved.await.err().or(error);
                }
                let projects = pins;
                cx.update(|cx| asker.answer(Ok(Answer::Unloaded { projects, error }), cx));
            })
            .detach();
            return None;
        }
        Command::Load { project, pinned } => {
            AgentRegistry::reload_workspace(project.clone(), pinned, cx);
            super::attach_windows(&project, cx);
        }
        Command::BeginMove { projects, folders } => {
            let clients = Holds::<Clients>::state_mut(cx);
            if clients.others_move(asker.client) {
                return Some(Err(ChatError::ProjectMoving));
            }
            clients.moving = Some(asker.client);
            let begun = AgentRegistry::begin_folder_move(projects, folders, cx);
            answer_once_saved(asker, begun, cx);
            return None;
        }
        Command::FinishMove => {
            let clients = Holds::<Clients>::state_mut(cx);
            if clients.others_move(asker.client) {
                return done();
            }
            clients.moving = None;
            answer_once_saved(asker, AgentRegistry::finish_folder_move(cx), cx);
            return None;
        }
        Command::Phone(command) => {
            return Phone::command(command, move |answer, cx| asker.answer(answer, cx), cx);
        }
        Command::Remote { mut command } => {
            let answer = command.answer_there();
            AgentRegistry::handle_remote_command(*command, cx);
            let Some(answer) = answer else {
                return Some(Ok(Answer::Remote(None)));
            };
            cx.spawn(async move |cx| {
                let answer = answer.await;
                cx.update(|cx| asker.answer(Ok(Answer::Remote(answer)), cx));
            })
            .detach();
            return None;
        }
        Command::RemoteState {
            git,
            has_phones,
            again,
        } => {
            if again && let Some(client) = client(asker.client, cx) {
                client.remote = Default::default();
            }
            let changes = remote_state(asker, &git, has_phones, cx);
            return Some(Ok(Answer::RemoteState(changes.map(Box::new))));
        }
        command => return start_for_accounts(asker, command, cx),
    }
    done()
}

/// What changed on the phones since the client asked last.
fn remote_state(
    asker: Asker,
    git: &BTreeMap<PathBuf, GitOverviewDto>,
    has_phones: bool,
    cx: &mut Cx<'_>,
) -> Option<RemoteChanges> {
    let now = AgentRegistry::remote_sync_fingerprint(git, has_phones, cx);
    if client(asker.client, cx)?.remote.0.replace(now) == Some(now) {
        return None;
    }
    let snapshots = AgentRegistry::build_remote_snapshots(git, has_phones, cx);
    Some(client(asker.client, cx)?.remote.1.changes(snapshots))
}

fn answer_once_saved(asker: Asker, saved: Task<Result<(), StoreError>>, cx: &Cx<'_>) {
    cx.spawn(async move |cx| {
        let result = saved.await.map_err(ChatError::NotSaved);
        cx.update(|cx| asker.answer(result.map(|()| Answer::Nothing), cx));
    })
    .detach();
}

/// Commands about CLIs, accounts, and settings that no single project owns.
fn start_for_accounts(asker: Asker, command: Command, cx: &mut Cx<'_>) -> Now {
    match command {
        Command::DetectClis { all: true } => SharedCliState::ensure_all_detected(cx),
        Command::DetectClis { all: false } => SharedCliState::ensure_detected(cx),
        Command::RecheckClis { folder } => SharedCliState::recheck_all(folder, cx),
        Command::InstallCli { provider } => {
            return Some(Ok(Answer::Changed(SharedCliState::install_cli(
                provider, cx,
            ))));
        }
        Command::UpdateCli { provider } => {
            return Some(Ok(Answer::Changed(SharedCliState::update_cli(
                provider, cx,
            ))));
        }
        Command::SignIn {
            provider,
            profile_id,
        } => {
            let login = SharedCliState::trigger_account_login(provider, profile_id.as_deref(), cx);
            return Some(login.map(|login| {
                let asks_code = login.as_ref().map(|l| matches!(l, AccountLogin::Code(_)));
                if let Some(AccountLogin::Code(sender)) = login {
                    late::sign_in_started(asker.client, provider, sender, cx);
                }
                Answer::SignIn { asks_code }
            }));
        }
        Command::SignInCode { provider, code } => {
            let taken = late::sign_in_code(asker.client, provider, code, cx);
            return Some(Ok(Answer::Changed(taken)));
        }
        Command::LoadModels { provider } => {
            ModelCatalog::when_settled(provider, cx, move |cx| {
                asker.answer(Ok(Answer::Nothing), cx);
            });
            return None;
        }
        Command::RefreshCredits => ResetCreditStore::refresh_stale(cx),
        Command::RedeemCredit {
            profile_id,
            credit_id,
        } => ResetCreditStore::redeem(&profile_id, credit_id, cx),
        Command::KeyStored { stored } => StoredApiKeyStatus::record(stored, cx),
        Command::ResetAccount { profile_id } => {
            let profile = cx.profiles().and_then(|p| p.profile_by_id(&profile_id));
            let Some(profile) = profile.cloned() else {
                return Some(Err(ChatError::AccountNotFound(profile_id)));
            };
            AgentRegistry::reset_profile_account(&profile, cx);
        }
        Command::CodexNetwork { enabled } => {
            AgentRegistry::set_codex_network_access_all(enabled, cx);
        }
        Command::ApprovalMode { project, mode } => {
            AgentRegistry::push_approval_mode(&project, mode, cx);
        }
        Command::ParkIdle { except } => {
            let except = except.and_then(|(project, chat)| find(&project, &chat, cx).ok());
            AgentRegistry::park_idle_subprocesses(except, cx);
        }
        Command::Import(ImportCommand::DiscoverProjects) => {
            AgentRegistry::discover_external_projects(cx, move |result, cx| {
                asker.answer(result.map(Answer::ExternalProjects), cx);
            });
            return None;
        }
        Command::Import(ImportCommand::ScanChats { project }) => {
            AgentRegistry::scan_external_chats(&project, cx, move |result, cx| {
                asker.answer(result.map(Answer::ExternalChats), cx);
            });
            return None;
        }
        Command::Import(ImportCommand::ImportChats { project, selection }) => {
            AgentRegistry::import_external_chats(&project, selection, cx, move |result, cx| {
                asker.answer(result.map(Answer::ImportedChats), cx);
            });
            return None;
        }
        Command::Import(ImportCommand::UndoImport { project, chats }) => {
            AgentRegistry::undo_import_chats(&project, chats, cx, move |result, cx| {
                asker.answer(result.map(Answer::UndoneImport), cx);
            });
            return None;
        }
        command @ (Command::Pilot { .. } | Command::Routine { .. }) => {
            return computers::ask_editor(asker, command, cx);
        }
        // `start` handles all others.
        _ => {}
    }
    done()
}

fn transcripts(project: &Path, chats: &[String], cx: &Cx<'_>) -> Vec<Transcript> {
    let registry = cx.try_global::<AgentRegistry>();
    let Some(runtime) = registry.and_then(|registry| registry.workspaces.get(project)) else {
        return Vec::new();
    };
    let open = chats.iter().filter_map(|id| runtime.session_by_chat_id(id));
    open.map(|chat| Transcript {
        chat_id: chat.chat_id.clone(),
        updated_at_secs: runtime.saved.used_at(&chat.chat_id),
        messages: chat.messages.clone(),
    })
    .collect()
}

fn start_chat(
    asker: Asker,
    project: &Path,
    chat: StartChat,
    cx: &mut Cx<'_>,
) -> Result<Answer, ChatError> {
    let targeted = chat.target.is_some();
    let start = ChatStart {
        target: chat.target,
        model: chat.model,
        thinking: chat.thinking.map(|thinking| PilotThinking {
            option: thinking.option,
            value: thinking.value,
        }),
        own: chat.own,
        environment: Env(cx
            .terminal_environment(asker.client, project)
            .unwrap_or_default()),
    };
    let created = AgentRegistry::create_chat(
        project,
        chat.provider,
        chat.profile_id.as_deref(),
        start,
        chat.prompt.as_deref(),
        chat.title,
        cx,
    )?;
    if targeted && let Some(client) = client(asker.client, cx) {
        let chat = (project.to_path_buf(), created.chat_id.clone());
        client.targets.push(chat);
    }
    Ok(Answer::Chat(created.chat_id))
}
