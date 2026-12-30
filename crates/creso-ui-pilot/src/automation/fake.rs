//! Agent services for tests, without agents.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use creso_agents::ProviderId;
use creso_chats_client::words::ChatError;
use creso_kit::App;

use super::{AutomationHost, Done, NextPrompt, Readiness, TurnCallback, UnattendedChat};

/// A chat whose agent works.
pub(crate) const STILL_WORKS: &str = "still-works";
/// A chat without an agent in which messages wait.
pub(crate) const QUEUES: &str = "queues";
/// A chat that is not there.
pub(crate) const GONE: &str = "gone";
/// An archived chat that restores cleanly and can then be continued.
pub(crate) const ARCHIVED: &str = "archived";
/// An archived chat whose restore fails.
pub(crate) const ARCHIVED_BROKEN: &str = "archived-broken";
/// An open chat that never received its opening workflow prompt (empty transcript).
pub(crate) const EMPTY: &str = "empty-chat";

#[derive(Default)]
struct FakeLog {
    continued: Vec<NextPrompt>,
    started: Vec<UnattendedChat>,
    restored: Vec<String>,
}

fn log() -> &'static Mutex<FakeLog> {
    static LOG: OnceLock<Mutex<FakeLog>> = OnceLock::new();
    LOG.get_or_init(|| Mutex::new(FakeLog::default()))
}

/// Clears and returns nothing; tests isolate by project path when reading recorded calls.
pub(crate) fn take_recorded(chat_id: &str) -> (Vec<NextPrompt>, Vec<UnattendedChat>, Vec<String>) {
    let Ok(mut guard) = log().lock() else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let continued = guard
        .continued
        .extract_if(.., |next| next.chat_id == chat_id)
        .collect();
    let started = guard
        .started
        .extract_if(.., |chat| chat.project.to_string_lossy().contains(chat_id))
        .collect();
    let restored = guard.restored.extract_if(.., |id| id == chat_id).collect();
    (continued, started, restored)
}

/// Claude is installed, Codex is not; every chat starts unless its provider is `Grok`
/// (which simulates a missing CLI on continue).
pub(crate) struct FakeHost;

impl AutomationHost for FakeHost {
    fn for_each_project(&self, _: &App, _: &mut dyn FnMut(&Path)) {}
    fn readiness(&self, _: &Path, _: &App) -> Readiness {
        Readiness::Ready
    }
    fn ensure_cli_detection(&self, _: &mut App) {}
    fn wait_for_cli_detection(&self, _: &mut App) -> Option<async_channel::Receiver<()>> {
        None
    }
    fn is_installed(&self, provider: ProviderId, _: &App) -> bool {
        provider == ProviderId::Claude
    }
    fn preferred_config(&self, _: &Path, _: ProviderId, _: &App) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    fn start_chat(&self, chat: UnattendedChat, started: Done<String>, cx: &mut App) {
        if let Ok(mut guard) = log().lock() {
            guard.started.push(chat);
        }
        cx.defer(|cx| started(Ok(String::from("chat-1")), cx));
    }
    fn continue_chat(&self, _: &Path, next: NextPrompt, sent: Done<()>, cx: &mut App) {
        let restored = log()
            .lock()
            .is_ok_and(|guard| guard.restored.contains(&next.chat_id));
        if let Ok(mut guard) = log().lock() {
            guard.continued.push(next.clone());
        }
        let answer = if next.provider == ProviderId::Grok {
            Err(ChatError::AutomationCliMissing(ProviderId::Grok))
        } else if next.provider == ProviderId::Cursor {
            Err(ChatError::ReconnectFailed {
                provider: ProviderId::Cursor,
                reason: String::from("spawn_failed"),
            })
        } else {
            match next.chat_id.as_str() {
                STILL_WORKS => Err(ChatError::RunChatBusy),
                QUEUES => Err(ChatError::RunChatQueue),
                GONE | ARCHIVED_BROKEN => Err(ChatError::RunChatInactive),
                ARCHIVED if !restored => Err(ChatError::RunChatInactive),
                _ => Ok(()),
            }
        };
        cx.defer(|cx| sent(answer, cx));
    }
    fn is_working_chat(&self, _: &Path, chat_id: &str, _: &App) -> bool {
        chat_id == STILL_WORKS
    }
    fn is_open_chat(&self, _: &Path, _: &str, _: &App) -> bool {
        false
    }
    fn chat_is_empty(&self, _: &Path, chat_id: &str, _: &App) -> bool {
        chat_id == EMPTY
    }
    fn chat_provider(&self, _: &Path, chat_id: &str, _: &App) -> Option<ProviderId> {
        (chat_id == STILL_WORKS).then_some(ProviderId::Claude)
    }
    fn is_archived_chat(&self, _: &Path, chat_id: &str, _: &App) -> bool {
        matches!(chat_id, ARCHIVED | ARCHIVED_BROKEN)
    }
    fn newest_chat(&self, _: &Path, _: &Path, _: &str, _: &App) -> Option<String> {
        None
    }
    fn restore_chat(&self, _: &Path, chat_id: &str, done: Done<String>, cx: &mut App) {
        let id = chat_id.to_owned();
        if chat_id == ARCHIVED {
            if let Ok(mut guard) = log().lock() {
                guard.restored.push(id.clone());
            }
            cx.defer(move |cx| done(Ok(id), cx));
        } else {
            cx.defer(|cx| done(Err(ChatError::ArchivedChatNotFound), cx));
        }
    }
    fn watch_turn(&self, _: &Path, _: String, _: TurnCallback, _: &mut App) {}
    fn unwatch_turn(&self, _: &Path, _: &str, _: &mut App) {}
    fn stop_chat(&self, _: &Path, _: &str, _: &mut App) {}
}
