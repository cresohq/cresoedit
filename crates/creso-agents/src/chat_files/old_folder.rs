//! Reads the chats of one project from the folder `agent-chats/` of earlier versions.
//!
//! Nothing here writes. An older editor may be running and own these files, and they are the user's
//! backup.
//!
//! The formats, all with `schema_version` 1:
//!
//! - `<project>.json` with all chats, the archived ones among them (up to 1.4);
//! - next to it `<project>.archive.json` with the archived chats, read by 1.5 and later;
//! - next to it `<project>.archive-index.json` with a list of the archive, and
//!   `<project>.archive-index.chats/` with a file per archived chat (since 1.5).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

use super::error::{ChatFilesError, ProblemKind};
use crate::ProviderId;

/// The last schema of the old folder. Versions up to 4.6.0 start empty when they find another.
const SCHEMA_VERSION: u32 = 1;

/// The files that change. Transcripts are never written twice under the same name.
const FILES: [&str; 3] = ["json", "archive.json", "archive-index.json"];

/// What tells whether a file was written since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Stamp {
    size: u64,
    modified_nanos: u64,
}

impl Stamp {
    /// Whether a later write is sure to give another time. Some file systems count in steps of up
    /// to two seconds.
    pub(super) fn is_final(self, now_nanos: u128) -> bool {
        u128::from(self.modified_nanos) + 3_000_000_000 < now_nanos
    }
}

/// One chat of the old folder.
pub(super) struct OldChat {
    pub(super) id: String,
    /// Fingerprint of exactly what the old folder has.
    pub(super) version: String,
    /// Place in its list.
    pub(super) position: usize,
    /// Everything but the messages and the queue.
    pub(super) fields: Map<String, Value>,
    pub(super) messages: Box<RawValue>,
    pub(super) queue: Map<String, Value>,
    pub(super) path: PathBuf,
}

/// Takes what is read.
pub(super) trait Sink {
    /// Whether this version of the chat is needed. Spares reading its messages.
    fn wants(&self, id: &str, version: &str) -> bool;
    fn take(&mut self, chat: OldChat) -> Result<(), ChatFilesError>;
    fn last_chat_number(&mut self, number: u64);
    fn problem(&mut self, path: &Path, chat_id: Option<&str>, kind: ProblemKind, detail: String);
}

/// The names of all projects in the old folder.
pub(super) fn projects(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut projects = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        if let Some((project, suffix)) = name.to_string_lossy().split_once('.')
            && project.len() == 16
            && project.bytes().all(|byte| byte.is_ascii_hexdigit())
            && FILES.contains(&suffix)
        {
            projects.push(project.to_owned());
        }
    }
    projects.sort_unstable();
    projects.dedup();
    Ok(projects)
}

/// The state of a project's files. Missing ones are left out.
pub(super) fn stamps(dir: &Path, project: &str) -> io::Result<BTreeMap<String, Stamp>> {
    let mut stamps = BTreeMap::new();
    for suffix in FILES {
        let name = format!("{project}.{suffix}");
        let metadata = match fs::metadata(dir.join(&name)) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        let modified = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        stamps.insert(
            name,
            Stamp {
                size: metadata.len(),
                modified_nanos: u64::try_from(modified.as_nanos()).unwrap_or(u64::MAX),
            },
        );
    }
    Ok(stamps)
}

/// The part of a chat that decides which of two versions counts.
#[derive(Deserialize)]
struct Key {
    id: String,
    provider: String,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    updated_at_secs: u64,
}

impl Key {
    fn is_known(&self) -> bool {
        ProviderId::from_stored_key(&self.provider).is_some()
    }
}

/// Name of an archived chat's file.
#[derive(Deserialize)]
struct TranscriptId {
    chat_hash: u64,
    timestamp: u64,
    process: u32,
    sequence: u64,
}

impl TranscriptId {
    fn path(&self, directory: &Path) -> PathBuf {
        directory.join(format!(
            "{:016x}-{:016x}-{:08x}-{:016x}.json",
            self.chat_hash, self.timestamp, self.process, self.sequence
        ))
    }
}

/// The part of an index entry that is needed. The index has the newer title and time.
#[derive(Deserialize)]
struct IndexEntry {
    id: String,
    title: Option<String>,
    title_locked: Option<bool>,
    #[serde(default)]
    updated_at_secs: u64,
    transcript: TranscriptId,
}

enum Source<'a> {
    /// The chat itself, in this file.
    Here(&'a Path, &'a RawValue),
    /// An entry of the index, and its transcript.
    Listed(IndexEntry, &'a RawValue),
    /// A transcript found without an index.
    Unlisted(PathBuf),
}

struct Found<'a> {
    updated_at_secs: u64,
    position: usize,
    source: Source<'a>,
}

/// Reads all chats of `project`, deciding like 4.6.0 which version of a chat counts.
/// Whatever can be read of a damaged file is taken.
pub(super) fn read(dir: &Path, project: &str, sink: &mut impl Sink) -> Result<(), ChatFilesError> {
    let path = |suffix: &str| dir.join(format!("{project}.{suffix}"));
    let transcripts = path("archive-index.chats");
    // The index first: a chat is written there before it leaves the active file. If it moves in
    // the meantime, the changed time of the index makes sure that it is read again.
    let index_path = path("archive-index.json");
    let active_path = path("json");
    let split_path = path("archive.json");
    // Without one of them it is not known which chats of the others are deleted or out of date.
    let (Ok(index_text), Ok(active_text), Ok(split_text)) = (
        read_text(&index_path, sink),
        read_text(&active_path, sink),
        read_text(&split_path, sink),
    ) else {
        return Ok(());
    };

    let mut archived: HashMap<String, Found<'_>> = HashMap::new();
    let has_index = index_text.is_some();
    if let Some(text) = &index_text {
        let Some(index) = parse(&index_path, text, sink) else {
            return Ok(());
        };
        let mut damaged = index.damaged;
        for (position, raw) in index.chats.into_iter().enumerate() {
            match serde_json::from_str::<IndexEntry>(raw.get()) {
                Ok(entry) => {
                    let id = entry.id.clone();
                    let found = Found {
                        updated_at_secs: entry.updated_at_secs,
                        position,
                        source: Source::Listed(entry, raw),
                    };
                    archived.insert(id, found);
                }
                Err(err) => {
                    damaged = true;
                    sink.problem(&index_path, None, ProblemKind::OldDamaged, err.to_string());
                }
            }
        }
        if damaged {
            find_unlisted(&transcripts, &mut archived, sink);
        }
    }

    let mut active: Vec<(Key, Found<'_>)> = Vec::new();
    for (file, text) in [(&active_path, &active_text), (&split_path, &split_text)] {
        let Some(text) = text else { continue };
        let is_split = file == &split_path;
        let Some(parsed) = parse(file, text, sink) else {
            return Ok(());
        };
        if !is_split {
            sink.last_chat_number(parsed.last_chat_number.unwrap_or_default());
        }
        for (position, raw) in parsed.chats.into_iter().enumerate() {
            let key = match serde_json::from_str::<Key>(raw.get()) {
                Ok(key) => key,
                Err(err) => {
                    sink.problem(file, None, ProblemKind::OldDamaged, err.to_string());
                    continue;
                }
            };
            let found = Found {
                updated_at_secs: key.updated_at_secs,
                position,
                source: Source::Here(file, raw),
            };
            if !key.is_known() || !(is_split || key.archived) {
                active.push((key, found));
            } else if !(is_split && has_index)
                && archived
                    .get(&key.id)
                    .is_none_or(|other| other.updated_at_secs < key.updated_at_secs)
            {
                // A split archive next to an index is out of date: what is missing in the index was
                // deleted. The active file has archived chats only when version 1.4 or older wrote
                // it last, and that does not know the index.
                archived.insert(key.id, found);
            }
        }
    }

    let mut seen = HashSet::new();
    let mut chats = Vec::new();
    for (key, found) in active {
        // After an interrupted move a chat is in both. The archive wins unless the active one is
        // newer, which it is after a restore.
        let stale = archived
            .get(&key.id)
            .is_some_and(|other| other.updated_at_secs >= key.updated_at_secs);
        if !stale && seen.insert(key.id.clone()) {
            archived.remove(&key.id);
            chats.push((key.id, found));
        }
    }
    let mut archived: Vec<_> = archived.into_iter().collect();
    archived.sort_by_key(|(_, found)| found.position);
    for (id, found) in chats {
        read_chat(&id, found, false, &transcripts, sink)?;
    }
    for (id, found) in archived {
        read_chat(&id, found, true, &transcripts, sink)?;
    }
    Ok(())
}

fn read_chat(
    id: &str,
    found: Found<'_>,
    is_archived: bool,
    transcripts: &Path,
    sink: &mut impl Sink,
) -> Result<(), ChatFilesError> {
    let (path, version, text, entry) = match found.source {
        Source::Here(path, raw) => {
            let version = fingerprint(raw.get());
            (path.to_path_buf(), version, Cow::Borrowed(raw.get()), None)
        }
        Source::Listed(entry, raw) => {
            let version = fingerprint(raw.get());
            if !sink.wants(id, &version) {
                return Ok(());
            }
            let path = entry.transcript.path(transcripts);
            let Ok(text) = read_text(&path, sink) else {
                return Ok(());
            };
            let Some(text) = text else {
                // An older editor that is just moving the chat has changed the index as well, so
                // it is read again. Otherwise the transcript is gone.
                let detail = String::from("the transcript is missing");
                sink.problem(&path, Some(id), ProblemKind::OldDamaged, detail);
                return Ok(());
            };
            (path, version, Cow::Owned(text), Some(entry))
        }
        Source::Unlisted(path) => {
            let Ok(Some(text)) = read_text(&path, sink) else {
                return Ok(());
            };
            (path, fingerprint(&text), Cow::Owned(text), None)
        }
    };
    if !sink.wants(id, &version) {
        return Ok(());
    }
    let Parts {
        mut fields,
        messages,
        queue,
    } = match take_apart(&text) {
        Ok(parts) => parts,
        Err(err) => {
            sink.problem(&path, Some(id), ProblemKind::OldDamaged, err.to_string());
            return Ok(());
        }
    };
    if fields.get("id").and_then(Value::as_str) != Some(id) {
        let detail = String::from("the transcript belongs to another chat");
        sink.problem(&path, Some(id), ProblemKind::OldDamaged, detail);
        return Ok(());
    }
    let mut set = |key: &str, value: Value| {
        fields.insert(key.to_owned(), value);
    };
    if is_archived {
        set("archived", true.into());
    }
    if let Some(entry) = entry {
        set("updated_at_secs", entry.updated_at_secs.into());
        if let Some(title) = entry.title {
            set("title", title.into());
        }
        if let Some(locked) = entry.title_locked {
            set("title_locked", locked.into());
        }
    }
    sink.take(OldChat {
        id: id.to_owned(),
        version,
        position: found.position,
        fields,
        messages,
        queue,
        path,
    })
}

/// Transcripts that a damaged index does not name any more. Of several for a chat the newest counts.
fn find_unlisted(
    transcripts: &Path,
    archived: &mut HashMap<String, Found<'_>>,
    sink: &mut impl Sink,
) {
    let entries = match fs::read_dir(transcripts) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return,
        Err(err) => {
            sink.problem(transcripts, None, ProblemKind::Unreadable, err.to_string());
            return;
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => paths.push(entry.path()),
            Err(err) => sink.problem(transcripts, None, ProblemKind::Unreadable, err.to_string()),
        }
    }
    paths.sort_unstable();
    for (position, path) in paths.into_iter().enumerate() {
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let Ok(Some(text)) = read_text(&path, sink) else {
            continue;
        };
        let key = match serde_json::from_str::<Key>(&text) {
            Ok(key) => key,
            Err(err) => {
                sink.problem(&path, None, ProblemKind::OldDamaged, err.to_string());
                continue;
            }
        };
        let newer = match archived.get(&key.id) {
            Some(Found {
                source: Source::Unlisted(_),
                updated_at_secs,
                ..
            }) => *updated_at_secs < key.updated_at_secs,
            Some(_) => false,
            None => true,
        };
        if newer {
            let found = Found {
                updated_at_secs: key.updated_at_secs,
                position,
                source: Source::Unlisted(path),
            };
            archived.insert(key.id, found);
        }
    }
}

/// A file is there but could not be read. It was reported.
struct Unreadable;

/// Reads a file that may be missing. Bytes that are not text are replaced and reported.
fn read_text(path: &Path, sink: &mut impl Sink) -> Result<Option<String>, Unreadable> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            sink.problem(path, None, ProblemKind::Unreadable, err.to_string());
            return Err(Unreadable);
        }
    };
    Ok(Some(String::from_utf8(bytes).unwrap_or_else(|err| {
        sink.problem(path, None, ProblemKind::OldDamaged, err.to_string());
        String::from_utf8_lossy(err.as_bytes()).into_owned()
    })))
}

fn fingerprint(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

struct Parts {
    fields: Map<String, Value>,
    messages: Box<RawValue>,
    queue: Map<String, Value>,
}

fn take_apart(chat: &str) -> Result<Parts, serde_json::Error> {
    let mut raw: BTreeMap<String, Box<RawValue>> = serde_json::from_str(chat)?;
    let messages = raw
        .remove("messages")
        .ok_or_else(|| serde::de::Error::missing_field("messages"))?;
    let queue = raw
        .remove("queue")
        .map(|queue| serde_json::from_str(queue.get()))
        .transpose()?
        .unwrap_or_default();
    let mut fields = Map::new();
    for (key, value) in raw {
        fields.insert(key, serde_json::from_str(value.get())?);
    }
    Ok(Parts {
        fields,
        messages,
        queue,
    })
}

/// What could be read of a file with a list of chats.
#[derive(Default)]
struct ChatList<'a> {
    schema_version: Option<u32>,
    last_chat_number: Option<u64>,
    chats: Vec<&'a RawValue>,
    damaged: bool,
}

/// Reads a file with a list of chats up to where it is damaged. `None` when a newer version wrote it.
fn parse<'a>(path: &Path, text: &'a str, sink: &mut impl Sink) -> Option<ChatList<'a>> {
    let mut list = ChatList::default();
    let mut json = serde_json::Deserializer::from_str(text);
    let read = ListSeed(&mut list)
        .deserialize(&mut json)
        .and_then(|()| json.end())
        .map_err(|err| err.to_string());
    let read = read.and_then(|()| {
        if list.schema_version.is_none() {
            Err(String::from("the file has no schema_version"))
        } else {
            Ok(())
        }
    });
    if let Some(found) = list.schema_version.filter(|found| *found > SCHEMA_VERSION) {
        let detail = format!("schema_version {found}");
        sink.problem(path, None, ProblemKind::Newer, detail);
        return None;
    }
    if let Err(detail) = read {
        list.damaged = true;
        sink.problem(path, None, ProblemKind::OldDamaged, detail);
    }
    Some(list)
}

/// Fills the list while reading, so that it has what came before a damaged part.
struct ListSeed<'l, 'a>(&'l mut ChatList<'a>);

impl<'de> DeserializeSeed<'de> for ListSeed<'_, 'de> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ListSeed<'_, 'de> {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a file with a list of chats")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "schema_version" => self.0.schema_version = Some(map.next_value()?),
                "last_chat_number" => self.0.last_chat_number = Some(map.next_value()?),
                "chats" => map.next_value_seed(ChatsSeed(&mut self.0.chats))?,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(())
    }
}

struct ChatsSeed<'l, 'a>(&'l mut Vec<&'a RawValue>);

impl<'de> DeserializeSeed<'de> for ChatsSeed<'_, 'de> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for ChatsSeed<'_, 'de> {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a list of chats")
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        while let Some(chat) = seq.next_element()? {
            self.0.push(chat);
        }
        Ok(())
    }
}
