//! Fetches the chats of the old folder into the new one, as often as an older editor changes them.
//!
//! Every chat file remembers which version of which old chat it came from, so there is no order in
//! which stopping could lose or double anything: what was not written yet is written next time.
//! The list of old files that were dealt with is written last and only saves reading them again.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use creso_core::clock::unix_nanos;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::disk::{self, Batch};
use super::error::{At as _, ChatFileProblem, ChatFilesError, ProblemKind};
use super::file::{self, Body, Header, Labels, Origin};
use super::old_folder::{self, OldChat, Sink, Stamp};
use super::shape::Shape;
use super::{CHAT_FILES_FORMAT, ChatFiles, chat_file_name, project_key};
use crate::stored_chat::parse_hash_title;

/// Name of the file that remembers the old files.
pub(super) const LEDGER: &str = "taken.json";

/// What a takeover changed, as chat ids. What could not be read is in
/// [`ChatFiles::take_problems`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Takeover {
    /// Chats that were not there before.
    pub added: Vec<String>,
    /// Chats that only went on in the older editor.
    pub updated: Vec<String>,
    /// New copies of chats that went on in both places.
    pub copies: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Ledger {
    format: u32,
    /// The old files and their state when everything in them had been taken over.
    files: BTreeMap<String, Stamp>,
}

impl ChatFiles {
    /// Takes over the chats of `project` from the folder `old_dir` of earlier versions, which is
    /// only read. Does nothing when its files have not changed since the last time.
    ///
    /// Call it before the project's chats are loaded: it may replace a chat that nobody continued
    /// here.
    ///
    /// # Errors
    ///
    /// Returns an error when a chat cannot be written. The next call goes on from there.
    pub fn take_over(
        &mut self,
        old_dir: &Path,
        project: &Path,
    ) -> Result<Takeover, ChatFilesError> {
        let mut result = Takeover::default();
        self.take_over_key(old_dir, &project_key(project), &mut result)?;
        Ok(result)
    }

    /// Takes over the chats of all projects, see [`Self::take_over`].
    ///
    /// # Errors
    ///
    /// Returns the first error. The other projects are taken over nevertheless.
    pub fn take_over_all(&mut self, old_dir: &Path) -> Result<Takeover, ChatFilesError> {
        let mut result = Takeover::default();
        let mut first_error = None;
        for project in old_folder::projects(old_dir).at(old_dir)? {
            if let Err(err) = self.take_over_key(old_dir, &project, &mut result) {
                tracing::warn!(project, error = %err, "Could not take over the chats of a project");
                first_error.get_or_insert(err);
            }
        }
        first_error.map_or(Ok(result), Err)
    }

    fn take_over_key(
        &mut self,
        old_dir: &Path,
        project: &str,
        result: &mut Takeover,
    ) -> Result<(), ChatFilesError> {
        let dir = self.project_dir_of(project);
        let ledger_path = dir.join(LEDGER);
        let ledger = read_ledger(&ledger_path)?;
        let started = unix_nanos();
        let stamps = old_folder::stamps(old_dir, project).at(old_dir)?;
        if stamps == ledger.unwrap_or_default() {
            return Ok(());
        }
        let mut run = Run {
            here: newest_by_origin(self.headers(&dir)?),
            dir: &dir,
            files: self,
            result,
            last_chat_number: 0,
            batch: Batch::default(),
            settled: stamps.values().all(|stamp| stamp.is_final(started)),
        };
        old_folder::read(old_dir, project, &mut run)?;
        run.batch.finish()?;
        let (settled, number) = (run.settled, run.last_chat_number);
        if dir.is_dir() {
            disk::sync_dir(&dir).at(&dir)?;
        }
        self.raise_chat_number(&dir, |last| last.max(number))?;
        if settled && stamps == old_folder::stamps(old_dir, project).at(old_dir)? {
            let ledger = Ledger {
                format: CHAT_FILES_FORMAT,
                files: stamps,
            };
            self.write_json(&ledger_path, &ledger)?;
        }
        Ok(())
    }
}

fn read_ledger(path: &Path) -> Result<Option<BTreeMap<String, Stamp>>, ChatFilesError> {
    let Some(bytes) = disk::read_optional(path).at(path)? else {
        return Ok(None);
    };
    match serde_json::from_slice::<Ledger>(&bytes) {
        Ok(ledger) if ledger.format > CHAT_FILES_FORMAT => Err(ChatFilesError::UpdateNeeded {
            found: ledger.format,
        }),
        Ok(ledger) => Ok(Some(ledger.files)),
        Err(err) => {
            // Nothing in it is needed: the chat files know where they came from.
            tracing::warn!(path = %path.display(), error = %err, "Reading the old chats again");
            disk::remove_file(path).at(path)?;
            Ok(None)
        }
    }
}

/// For every old chat the file that follows it: the chat itself or its latest copy.
fn newest_by_origin(headers: Vec<(PathBuf, Header)>) -> HashMap<String, Header> {
    let mut newest: HashMap<String, Header> = HashMap::new();
    for (_, header) in headers {
        let id = header
            .origin
            .as_ref()
            .map_or(&header.id, |origin| &origin.id);
        if newest
            .get(id)
            .is_none_or(|other| copy_number(other) < copy_number(&header))
        {
            newest.insert(id.clone(), header);
        }
    }
    newest
}

fn copy_number(header: &Header) -> u32 {
    header.origin.as_ref().map_or(1, |origin| origin.copy)
}

struct Run<'a> {
    files: &'a mut ChatFiles,
    result: &'a mut Takeover,
    /// The project's folder.
    dir: &'a Path,
    here: HashMap<String, Header>,
    last_chat_number: u64,
    batch: Batch,
    /// Whether nothing needs to be read again next time.
    settled: bool,
}

impl Sink for Run<'_> {
    fn wants(&self, id: &str, version: &str) -> bool {
        self.here.get(id).is_none_or(|here| {
            !here.deleted
                && here
                    .origin
                    .as_ref()
                    .is_none_or(|origin| origin.version != version)
        })
    }

    fn take(&mut self, old: OldChat) -> Result<(), ChatFilesError> {
        let next = match Next::new(&old) {
            Ok(next) => next,
            Err(err) => {
                self.problem(
                    &old.path,
                    Some(&old.id),
                    ProblemKind::OldDamaged,
                    err.to_string(),
                );
                return Ok(());
            }
        };
        if next.is_empty() {
            return Ok(());
        }
        let Some(here) = self.here.get(&old.id).cloned() else {
            return self.add(old, &next, 1);
        };
        let taken = here.origin.as_ref();
        if taken.is_some_and(|taken| !taken.saved) {
            return self.replace(old, &next, here);
        }
        let new_messages = next.shape.conversation != here.conversation
            && taken.is_none_or(|taken| taken.conversation != next.shape.conversation);
        let keeps_own = !here.being_sent.is_empty()
            || taken.is_none_or(|taken| taken.conversation != here.conversation);
        if !new_messages {
            self.update_labels(&old, &next, here)
        } else if keeps_own {
            let copy = copy_number(&here).saturating_add(1);
            self.add(old, &next, copy)
        } else {
            self.replace(old, &next, here)
        }
    }

    fn last_chat_number(&mut self, number: u64) {
        self.last_chat_number = self.last_chat_number.max(number);
    }

    fn problem(&mut self, path: &Path, chat_id: Option<&str>, kind: ProblemKind, detail: String) {
        tracing::warn!(path = %path.display(), chat_id, detail, "Could not take over a chat file");
        self.settled &= !matches!(kind, ProblemKind::Unreadable | ProblemKind::Newer);
        self.files.problems.push(ChatFileProblem {
            path: path.to_path_buf(),
            chat_id: chat_id.map(str::to_owned),
            kind,
            detail,
        });
    }
}

impl Run<'_> {
    fn write(&mut self, path: &Path, header: &Header, body: &str) -> Result<(), ChatFilesError> {
        self.batch
            .push(self.files.prepare_chat(path, header, body)?)
    }

    /// Writes a chat that is not here yet, or a copy of one that went on in both places.
    fn add(&mut self, old: OldChat, next: &Next, copy: u32) -> Result<(), ChatFilesError> {
        let id = if copy == 1 {
            old.id.clone()
        } else {
            format!("{}~{copy}", old.id)
        };
        let path = self.dir.join(chat_file_name(&id));
        if path.exists() {
            // It could not be read, or it is from a newer version. `headers` reported it.
            self.settled = false;
            return Ok(());
        }
        let labels = Labels::of(&old.fields);
        if let Some(number) = parse_hash_title(labels.title()) {
            self.last_chat_number(number);
        }
        let mut header = next.header(&old, &id, copy);
        header.chat = old.fields;
        header.chat.insert(String::from("id"), id.clone().into());
        if copy > 1 {
            leave_agent_session(&mut header.chat);
            header.copy_of = Some(old.id);
        }
        self.write(&path, &header, &next.body)?;
        if copy == 1 {
            self.result.added.push(id);
        } else {
            self.result.copies.push(id);
        }
        Ok(())
    }

    /// Replaces a chat that nobody continued here. Its title, mark, and archive stay when the user
    /// changed them here.
    fn replace(&mut self, old: OldChat, next: &Next, here: Header) -> Result<(), ChatFilesError> {
        let mut header = next.header(&old, &here.id, copy_number(&here));
        header.chat = old.fields;
        header
            .chat
            .insert(String::from("id"), here.id.clone().into());
        if let Some(taken) = &here.origin {
            Labels::of(&here.chat).apply_changes(&taken.labels, &mut header.chat);
        }
        if here.copy_of.is_some() {
            leave_agent_session(&mut header.chat);
        }
        header.copy_of = here.copy_of;
        header.other = here.other;
        let path = self.dir.join(chat_file_name(&here.id));
        self.files.plain.remove(&path);
        self.write(&path, &header, &next.body)?;
        self.result.updated.push(here.id);
        Ok(())
    }

    /// The chat did not go on in the older editor: takes only a new title, mark, or archive, unless
    /// the user changed that here as well.
    fn update_labels(
        &mut self,
        old: &OldChat,
        next: &Next,
        mut here: Header,
    ) -> Result<(), ChatFilesError> {
        let path = self.dir.join(chat_file_name(&here.id));
        let Ok((_, body)) = file::read_parts(&path) else {
            // Loading it will report why. It is not needed to go on.
            self.settled = false;
            return Ok(());
        };
        let own = Labels::of(&here.chat);
        let mut origin = next.header(old, &here.id, copy_number(&here)).origin;
        if let (Some(before), Some(origin)) = (&here.origin, &mut origin) {
            origin.saved = true;
            origin.labels.apply_changes(&before.labels, &mut here.chat);
            own.apply_changes(&before.labels, &mut here.chat);
        }
        here.origin = origin;
        self.write(&path, &here, &body)
    }
}

/// The original goes on with the session of the agent. Two chats in one session would mix, so a copy
/// starts its own and tells it the conversation so far.
fn leave_agent_session(chat: &mut Map<String, Value>) {
    chat.insert(String::from("remote_session_id"), Value::Null);
    chat.insert(String::from("needs_history_handoff"), true.into());
}

/// An old chat on its way into a file here.
struct Next {
    body: String,
    shape: Shape,
}

impl Next {
    /// Fails when this version could not load the chat. Chats of unknown providers are taken as
    /// they are.
    fn new(old: &OldChat) -> Result<Self, serde_json::Error> {
        let mut queue = old.queue.clone();
        // Whether it was running then. It waits for the user now.
        queue.remove("resume");
        let mut body = format!("{{\"messages\":{}", old.messages.get());
        if !queue.is_empty() {
            body.push_str(",\"queue\":");
            body.push_str(&Value::Object(queue).to_string());
        }
        body.push('}');
        if file::unknown_provider(&old.fields).is_none() {
            file::parse_details(&old.fields)?;
            serde_json::from_str::<Body>(&body)?;
        }
        let shape = Shape::of(&body);
        Ok(Self { body, shape })
    }

    /// Chats nobody has written in are not kept, as in the old folder, and never replace one.
    const fn is_empty(&self) -> bool {
        self.shape.understood
            && self.shape.messages == 0
            && self.shape.queued == 0
            && self.shape.scheduled == 0
    }

    fn header(&self, old: &OldChat, id: &str, copy: u32) -> Header {
        let mut header = Header {
            format: CHAT_FILES_FORMAT,
            id: id.to_owned(),
            queue_paused: self.shape.queued + self.shape.scheduled > 0 || !self.shape.understood,
            origin: Some(Origin {
                id: old.id.clone(),
                copy,
                version: old.version.clone(),
                conversation: self.shape.conversation.clone(),
                position: old.position,
                saved: false,
                labels: Labels::of(&old.fields),
                other: Map::new(),
            }),
            ..Header::default()
        };
        header.describe(&self.shape);
        header
    }
}
