//! Fills the chat logic with chats for the tests of the crates above, which cannot reach it.

use std::path::Path;
use std::sync::Arc;

use creso_agents::{AgentRunState, ChatMessage, ChatMessageRole, ProviderId, UsageWindow};
use creso_chats::agent_panel::state::AgentSessionState;
use creso_chats::agent_registry::AgentRegistry;
use creso_chats::context::Cx;
use creso_chats_client::project::StoreLoadState;
use creso_kit::App;

use crate::here::AppChats as _;

/// Starts the chat logic without any project, and the copy of it.
pub fn start(cx: &mut App) {
    crate::link::connect_here(cx);
    AgentRegistry::init(&mut cx.chats());
}

fn add_chat(
    registry: &mut AgentRegistry,
    project: &Path,
    provider: ProviderId,
    title: String,
) -> String {
    let number = u64::try_from(registry.session_index.len()).unwrap_or_default();
    let runtime = registry.ensure_workspace_mut(project, false);
    let chat_id = runtime.alloc_chat_id(provider);
    let local_id = 900_000 + number;
    let mut chat = AgentSessionState::new(
        local_id,
        chat_id.clone(),
        project.to_path_buf(),
        provider,
        None,
        None,
        title,
    );
    chat.run_state = AgentRunState::Idle;
    chat.hub_connected = false;
    runtime.sessions.push(chat);
    registry
        .session_index
        .insert(local_id, project.to_path_buf());
    chat_id
}

/// Adds `count` idle, disconnected chats to the project at `project`. Returns the id of the first.
/// The copy knows them once everything that runs has finished.
pub fn add_idle_chats(
    project: &Path,
    provider: ProviderId,
    count: usize,
    cx: &mut App,
) -> Option<String> {
    let cx: &mut Cx<'_> = &mut cx.chats();
    cx.update_global::<AgentRegistry, _>(|registry, _| {
        let mut added = (0..count)
            .map(|index| add_chat(registry, project, provider, format!("Chat number {index}")));
        let first = added.next();
        added.for_each(drop);
        first
    })
}

/// Changes the chats of the project at `project`.
fn change_chats(project: &Path, cx: &mut App, mut change: impl FnMut(&mut AgentSessionState)) {
    let cx: &mut Cx<'_> = &mut cx.chats();
    cx.update_global::<AgentRegistry, _>(|registry, _| {
        let runtime = registry.ensure_workspace_mut(project, false);
        runtime.sessions.iter_mut().for_each(&mut change);
    });
}

/// Appends `count` replies to every chat of the project: the first names the chat, the others are
/// `filler`.
pub fn add_replies(project: &Path, count: usize, filler: &str, cx: &mut App) {
    change_chats(project, cx, |chat| {
        for index in 0..count {
            let id = u64::try_from(chat.messages.len()).unwrap_or_default();
            let text = if index == 0 {
                format!("A reply in {}", chat.title)
            } else {
                filler.to_owned()
            };
            chat.messages.push(Arc::new(ChatMessage {
                id,
                role: ChatMessageRole::Assistant,
                text,
                thinking: String::new(),
                tool_calls: Vec::new(),
                context_chips: Vec::new(),
                checkpoint: None,
                plan: None,
                is_streaming: false,
                created_at_secs: None,
                provider: None,
                answer_start: None,
            }));
        }
    });
}

/// Sets the usage limits every chat of the project shows.
pub fn set_quota(project: &Path, windows: &[UsageWindow], cx: &mut App) {
    change_chats(project, cx, |chat| {
        chat.usage.quota_windows = windows.to_vec();
    });
}

/// Sets the transient next-message suggestion on `chat_id` (or every chat when `chat_id` is `None`).
pub fn set_prompt_suggestion(
    project: &Path,
    chat_id: Option<&str>,
    suggestion: Option<&str>,
    cx: &mut App,
) {
    change_chats(project, cx, |chat| {
        if chat_id.is_none_or(|id| chat.chat_id == id) {
            chat.prompt_suggestion = suggestion.map(str::to_owned);
        }
    });
}

/// Makes the project have exactly one chat, which does what `state` says and waits for the
/// wake-up `wakeup`.
pub fn set_only_chat(
    project: &Path,
    state: AgentRunState,
    wakeup: Option<&creso_agents::ScheduledWakeup>,
    cx: &mut App,
) {
    let cx: &mut Cx<'_> = &mut cx.chats();
    cx.update_global::<AgentRegistry, _>(|registry, _| {
        registry
            .ensure_workspace_mut(project, false)
            .sessions
            .clear();
        add_chat(registry, project, ProviderId::Codex, String::from("#1"));
        let runtime = registry.ensure_workspace_mut(project, false);
        for chat in &mut runtime.sessions {
            chat.run_state = state;
            if let Some(wakeup) = wakeup {
                let change = creso_agents::WakeupChange::Scheduled(wakeup.clone());
                chat.background.apply_wakeup(change);
            }
        }
    });
}

/// Chats taken out of a project.
#[derive(Debug, Default)]
pub struct TakenChats(Vec<AgentSessionState>);

/// Takes the chats of the project out and marks its store as still loading, as right after
/// switching to a project whose chats are not read yet.
pub fn start_loading(project: &Path, cx: &mut App) -> TakenChats {
    let cx: &mut Cx<'_> = &mut cx.chats();
    cx.update_global::<AgentRegistry, _>(|registry, _| {
        let runtime = registry.ensure_workspace_mut(project, false);
        runtime.load_state = StoreLoadState::Loading;
        TakenChats(std::mem::take(&mut runtime.sessions))
    })
}

/// Ends the load started by [`start_loading`].
pub fn finish_loading(project: &Path, chats: TakenChats, cx: &mut App) {
    let cx: &mut Cx<'_> = &mut cx.chats();
    cx.update_global::<AgentRegistry, _>(|registry, _| {
        let runtime = registry.ensure_workspace_mut(project, false);
        runtime.sessions = chats.0;
        runtime.load_state = StoreLoadState::Loaded;
    });
}

/// Moves the archived chat `chat_id` back into the chat list without starting its agent, as a
/// finished restore does. `false` when the chat is not archived.
pub fn restore_archived(project: &Path, chat_id: &str, cx: &mut App) -> bool {
    let cx: &mut Cx<'_> = &mut cx.chats();
    let restored = cx.update_global::<AgentRegistry, _>(|registry, _| {
        let number = u64::try_from(registry.session_index.len()).unwrap_or_default();
        let runtime = registry.ensure_workspace_mut(project, false);
        let saved = runtime.saved.archived_chat(chat_id)?.load().ok()?;
        let local_id = 950_000 + number;
        let chat = AgentSessionState::from_saved(local_id, saved);
        if !runtime.saved.leave_archive(chat_id) {
            return None;
        }
        runtime.sessions.push(chat);
        registry
            .session_index
            .insert(local_id, project.to_path_buf());
        Some(())
    });
    restored.is_some()
}
