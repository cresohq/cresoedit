//! Read-only discovery and import of projects and chats from external coding tools
//! (Claude Code, Codex, and Antigravity).
//!
//! Adding another tool (such as Cursor or `OpenCode`) only requires implementing
//! `ExternalReader` and registering it in `all_readers`.

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
mod antigravity;
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
mod claude;
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
mod codex;
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
mod paths;
#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use creso_agents::chat_files::KnownImportIds;
use creso_agents::{
    ChatDelegation, ChatMessage, ExternalTool, ImportedFrom, StoredChat, StoredPromptQueue,
    UsageSnapshot, clamp_chat_title,
};
use creso_chats_client::protocol::{ExternalChatCandidate, ExternalChatScan, ExternalProject};

use self::paths::{default_temp_dirs, is_eligible_project_dir, normalize_project_path};

static IMPORT_SEQ: AtomicU64 = AtomicU64::new(1);

/// Directories where external tools store their local session history.
#[derive(Debug, Clone)]
pub(crate) struct ExternalLocations {
    pub(crate) claude_dir: PathBuf,
    pub(crate) codex_dir: PathBuf,
    /// Ordered Antigravity roots (app + CLI; never backup/IDE copies).
    pub(crate) antigravity_dirs: Vec<PathBuf>,
    pub(crate) home_dir: Option<PathBuf>,
    pub(crate) temp_dirs: Vec<PathBuf>,
}

impl ExternalLocations {
    /// Default locations for the current user across macOS, Linux, and Windows.
    #[must_use]
    pub(crate) fn default_user() -> Self {
        let home_dir = dirs::home_dir();
        let home = home_dir.clone().unwrap_or_default();
        let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home.join(".claude"), PathBuf::from);
        let codex_dir = std::env::var_os("CODEX_HOME")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home.join(".codex"), PathBuf::from);
        let gemini = home.join(".gemini");
        let antigravity_dirs = vec![gemini.join("antigravity"), gemini.join("antigravity-cli")];
        Self {
            claude_dir,
            codex_dir,
            antigravity_dirs,
            home_dir,
            temp_dirs: default_temp_dirs(),
        }
    }
}

/// Source handle pointing at the transcript file of a scanned external chat.
#[derive(Debug, Clone)]
pub(crate) struct SourceLocation {
    pub(crate) path: PathBuf,
    pub(crate) fallback_title: String,
    pub(crate) fallback_time_secs: u64,
}

/// Lightweight metadata discovered for one external chat without loading its full transcript.
#[derive(Debug, Clone)]
pub(crate) struct ScannedChat {
    pub(crate) tool: ExternalTool,
    pub(crate) external_id: String,
    pub(crate) project_path: PathBuf,
    pub(crate) title: String,
    pub(crate) updated_at_secs: u64,
    pub(crate) source: SourceLocation,
}

/// Result of one external tool's metadata scan.
#[derive(Debug, Default)]
pub(crate) struct ReaderScan {
    pub(crate) chats: Vec<ScannedChat>,
    pub(crate) unreadable: usize,
}

/// Full parsed conversation read from an external tool's transcript file.
#[derive(Debug)]
pub(crate) struct ImportedTranscript {
    pub(crate) title: String,
    pub(crate) updated_at_secs: u64,
    pub(crate) model_id: Option<String>,
    pub(crate) messages: Vec<Arc<ChatMessage>>,
}

/// Common interface implemented by each external tool reader.
pub(crate) trait ExternalReader: Send + Sync {
    fn scan(&self, locations: &ExternalLocations, target_project: Option<&Path>) -> ReaderScan;
    fn read_chat(&self, source: &SourceLocation) -> Result<ImportedTranscript, String>;
}

fn all_readers() -> [&'static dyn ExternalReader; 3] {
    static CLAUDE: claude::ClaudeReader = claude::ClaudeReader;
    static CODEX: codex::CodexReader = codex::CodexReader;
    static ANTIGRAVITY: antigravity::AntigravityReader = antigravity::AntigravityReader;
    [&CLAUDE, &CODEX, &ANTIGRAVITY]
}

fn reader_for(tool: ExternalTool) -> &'static dyn ExternalReader {
    static CLAUDE: claude::ClaudeReader = claude::ClaudeReader;
    static CODEX: codex::CodexReader = codex::CodexReader;
    static ANTIGRAVITY: antigravity::AntigravityReader = antigravity::AntigravityReader;
    match tool {
        ExternalTool::ClaudeCode => &CLAUDE,
        ExternalTool::Codex => &CODEX,
        ExternalTool::Antigravity => &ANTIGRAVITY,
    }
}

/// Collect candidates before taking the snapshot of CresoEdit sessions. A protocol
/// thread can receive a new session while a large directory is being scanned.
pub(crate) fn candidates(locations: &ExternalLocations, target: Option<&Path>) -> ReaderScan {
    let mut result = ReaderScan::default();
    for reader in all_readers() {
        let scan = reader.scan(locations, target);
        result.unreadable += scan.unreadable;
        result.chats.extend(scan.chats);
    }
    result
}

/// Discovers existing, eligible local project folders across all supported external tools,
/// ordered most recently used first.
#[must_use]
pub(crate) fn discover_projects(
    locations: &ExternalLocations,
    candidates: ReaderScan,
    creso_session_ids: &HashSet<String>,
) -> Vec<ExternalProject> {
    struct Accum {
        tools: BTreeSet<ExternalTool>,
        seen_chats: HashSet<(ExternalTool, String)>,
        last_used_secs: u64,
    }

    let mut by_path: BTreeMap<PathBuf, Accum> = BTreeMap::new();
    let mut eligibility_cache: HashMap<PathBuf, bool> = HashMap::new();

    for chat in candidates.chats {
        if creso_session_ids.contains(&chat.external_id) {
            continue;
        }
        let norm = normalize_project_path(&chat.project_path);
        let eligible = *eligibility_cache.entry(norm.clone()).or_insert_with(|| {
            is_eligible_project_dir(&norm, locations.home_dir.as_deref(), &locations.temp_dirs)
        });
        if !eligible {
            continue;
        }
        let entry = by_path.entry(norm).or_insert_with(|| Accum {
            tools: BTreeSet::new(),
            seen_chats: HashSet::new(),
            last_used_secs: 0,
        });
        if entry
            .seen_chats
            .insert((chat.tool, chat.external_id.clone()))
        {
            entry.tools.insert(chat.tool);
            entry.last_used_secs = entry.last_used_secs.max(chat.updated_at_secs);
        }
    }

    let mut projects: Vec<ExternalProject> = by_path
        .into_iter()
        .filter(|(_, acc)| !acc.seen_chats.is_empty())
        .map(|(path, acc)| {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .map_or_else(|| path.display().to_string(), ToOwned::to_owned);
            ExternalProject {
                path,
                name,
                tools: acc.tools.into_iter().collect(),
                chat_count: acc.seen_chats.len(),
                last_used_secs: acc.last_used_secs,
            }
        })
        .collect();

    projects.sort_by(|a, b| {
        Reverse(a.last_used_secs)
            .cmp(&Reverse(b.last_used_secs))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.path.cmp(&b.path))
    });
    projects
}

use std::collections::HashMap;

/// Scans unimported external chats for one local `project`, reading metadata only.
#[must_use]
pub(crate) fn scan_project_chats(
    candidates: ReaderScan,
    known: &KnownImportIds,
) -> ExternalChatScan {
    let (chats, unreadable) = scan_project_raw(candidates, known);
    let candidates = chats
        .into_iter()
        .map(|chat| ExternalChatCandidate {
            tool: chat.tool,
            external_id: chat.external_id,
            title: clamp_chat_title(&chat.title),
            updated_at_secs: chat.updated_at_secs,
        })
        .collect();
    ExternalChatScan {
        chats: candidates,
        unreadable,
    }
}

pub(crate) fn scan_project_raw(
    candidates: ReaderScan,
    known: &KnownImportIds,
) -> (Vec<ScannedChat>, usize) {
    let mut seen: HashSet<(ExternalTool, String)> = HashSet::new();
    let mut chats = Vec::new();
    let unreadable = candidates.unreadable;
    for chat in candidates.chats {
        if known.creso_session_ids.contains(&chat.external_id) {
            continue;
        }
        let key = (chat.tool, chat.external_id.clone());
        if known.imported.contains(&key) || !seen.insert(key) {
            continue;
        }
        chats.push(chat);
    }

    chats.sort_by(|a, b| {
        a.tool
            .cmp(&b.tool)
            .then_with(|| Reverse(a.updated_at_secs).cmp(&Reverse(b.updated_at_secs)))
            .then_with(|| a.external_id.cmp(&b.external_id))
    });
    (chats, unreadable)
}

/// Reads one scanned external chat's full transcript and converts it into a [`StoredChat`].
///
/// # Errors
///
/// Returns an error string when the transcript file cannot be read or has no user messages.
pub(crate) fn read_scanned_chat(project: &Path, item: ScannedChat) -> Result<StoredChat, String> {
    let canonical_project = normalize_project_path(project);
    let transcript = reader_for(item.tool).read_chat(&item.source)?;
    Ok(build_imported_stored_chat(
        &canonical_project,
        item.tool,
        item.external_id,
        transcript,
    ))
}

fn build_imported_stored_chat(
    project: &Path,
    tool: ExternalTool,
    external_id: String,
    transcript: ImportedTranscript,
) -> StoredChat {
    let provider = tool.provider();
    let seq = IMPORT_SEQ.fetch_add(1, Ordering::Relaxed);
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |dur| dur.as_secs());
    let id = format!("import-{}-{now_secs}-{seq}", provider.as_str());
    let updated_at_secs = transcript.updated_at_secs;

    StoredChat {
        id,
        provider,
        profile_id: None,
        profile_label: String::from("Default"),
        account_label: None,
        use_api_key: None,
        remote_session_id: None,
        previous_remote_session_id: None,
        model_id: transcript.model_id,
        title: clamp_chat_title(&transcript.title),
        title_locked: true,
        marked: false,
        cwd: project.to_path_buf(),
        target: None,
        messages: transcript.messages,
        usage: UsageSnapshot::default(),
        archived: true,
        needs_history_handoff: true,
        cancelled_wakeup_secs: None,
        setup_result: None,
        queue: StoredPromptQueue::default(),
        turn_running: false,
        updated_at_secs,
        opened_at_ms: updated_at_secs.saturating_mul(1000),
        delegation: ChatDelegation::Off,
        approval: None,
        imported_from: Some(ImportedFrom {
            tool,
            session_id: external_id,
        }),
    }
}
