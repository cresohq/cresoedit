//! The store, its crashes, and what it takes over. Everything happens in temporary folders.

mod examples;
mod kill;
mod measure;
mod moving;
mod older_editor;
mod takeover;
mod writing;

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::*;
use crate::{ChatMessage, ChatMessageRole, ProviderId, StoredChat, StoredPromptQueue};

pub(super) type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// A folder that does not exist, so its name is the same on every computer.
const PROJECT: &str = "/work/example";

fn project() -> &'static Path {
    Path::new(PROJECT)
}

fn message(id: u64, role: ChatMessageRole, text: &str) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: Some(1_700_000_000 + id),
        provider: None,
        answer_start: None,
    })
}

/// A chat with a user message for each of `texts`.
pub(super) fn chat(id: &str, texts: &[&str]) -> StoredChat {
    StoredChat {
        id: id.to_owned(),
        provider: ProviderId::Claude,
        profile_id: None,
        profile_label: String::from("Default"),
        account_label: None,
        use_api_key: None,
        remote_session_id: None,
        previous_remote_session_id: None,
        model_id: None,
        title: format!("Chat {id}"),
        title_locked: false,
        marked: false,
        cwd: PathBuf::from(PROJECT),
        target: None,
        messages: texts
            .iter()
            .zip(1..)
            .map(|(text, id)| message(id, ChatMessageRole::User, text))
            .collect(),
        usage: crate::UsageSnapshot::default(),
        archived: false,
        needs_history_handoff: false,
        cancelled_wakeup_secs: None,
        setup_result: None,
        queue: StoredPromptQueue::default(),
        turn_running: false,
        updated_at_secs: 1_700_000_000,
        opened_at_ms: 0,
        delegation: crate::ChatDelegation::Off,
        approval: None,
        imported_from: None,
    }
}

fn texts(chat: &StoredChat) -> Vec<&str> {
    chat.messages.iter().map(|m| m.text.as_str()).collect()
}

fn ids(files: &mut ChatFiles) -> TestResult<Vec<String>> {
    let list = files.list(project())?;
    Ok(list.chats.into_iter().map(|chat| chat.id).collect())
}

/// Every file below `dir` with its bytes, but the lock, which Windows lets nobody read.
fn contents(dir: &Path) -> TestResult<BTreeMap<PathBuf, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                open.push(path);
            } else if path.file_name().is_none_or(|name| name != "lock") {
                files.insert(path.strip_prefix(dir)?.to_path_buf(), fs::read(&path)?);
            }
        }
    }
    Ok(files)
}

fn copy_dir(from: &Path, to: &Path) -> TestResult {
    for (path, bytes) in contents(from)? {
        let target = to.join(path);
        fs::create_dir_all(target.parent().ok_or("no parent")?)?;
        fs::write(target, bytes)?;
    }
    Ok(())
}

/// Dates all files in `dir` back, so that they count as unchanged when nobody writes to them.
fn age(dir: &Path) -> TestResult {
    let past = SystemTime::now() - Duration::from_mins(10);
    for path in contents(dir)?.keys() {
        let file = fs::OpenOptions::new().write(true).open(dir.join(path))?;
        file.set_modified(past)?;
    }
    Ok(())
}
