//! Agent services for tests, without agents.

use std::collections::BTreeMap;
use std::path::Path;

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

/// Claude is installed, Codex is not; every chat starts.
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
    fn start_chat(&self, _: UnattendedChat, started: Done<String>, cx: &mut App) {
        cx.defer(|cx| started(Ok(String::from("chat-1")), cx));
    }
    fn continue_chat(&self, _: &Path, next: NextPrompt, sent: Done<()>, cx: &mut App) {
        let answer = match next.chat_id.as_str() {
            STILL_WORKS => Err(ChatError::RunChatBusy),
            QUEUES => Err(ChatError::RunChatQueue),
            GONE => Err(ChatError::RunChatInactive),
            _ => Ok(()),
        };
        cx.defer(|cx| sent(answer, cx));
    }
    fn is_working_chat(&self, _: &Path, chat_id: &str, _: &App) -> bool {
        chat_id == STILL_WORKS
    }
    fn is_open_chat(&self, _: &Path, _: &str, _: &App) -> bool {
        false
    }
    fn is_archived_chat(&self, _: &Path, _: &str, _: &App) -> bool {
        false
    }
    fn newest_chat(&self, _: &Path, _: &Path, _: &str, _: &App) -> Option<String> {
        None
    }
    fn restore_chat(&self, _: &Path, _: &str, _: Done<String>, _: &mut App) {}
    fn watch_turn(&self, _: &Path, _: String, _: TurnCallback, _: &mut App) {}
    fn unwatch_turn(&self, _: &Path, _: &str, _: &mut App) {}
    fn stop_chat(&self, _: &Path, _: &str, _: &mut App) {}
}
