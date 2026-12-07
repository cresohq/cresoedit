//! One-time import of combined and split chat stores written before the archive index.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use serde::de::{DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use tracing::warn;

use super::foreign::{Entry, parse_entry};
use super::{SCHEMA_VERSION, StoredChat, archive, workspace_hash};
use crate::AgentError;

pub(super) struct LegacyImport {
    directory: PathBuf,
    entries: HashMap<String, archive::ArchivedChat>,
}

impl LegacyImport {
    pub(super) fn new(store_dir: &Path, cwd: &Path) -> Self {
        Self {
            directory: archive::transcript_directory(store_dir, cwd),
            entries: HashMap::new(),
        }
    }

    pub(super) fn stage(&mut self, chat: &StoredChat, from_split: bool) -> Result<(), AgentError> {
        if self
            .entries
            .get(&chat.id)
            .is_none_or(|old| old.updated_at_secs < chat.updated_at_secs)
        {
            let entry = archive::stage_legacy_chat(&self.directory, chat, from_split)?;
            self.entries.insert(chat.id.clone(), entry);
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        store_dir: &Path,
        cwd: &Path,
        index_path: &Path,
    ) -> Result<Vec<archive::ArchivedChat>, AgentError> {
        let legacy_path = store_dir.join(format!("{:016x}.archive.json", workspace_hash(cwd)));
        let mut has_foreign = false;
        let had_split_archive = match File::open(&legacy_path) {
            Ok(file) => {
                read_chats(file, false, |entry| match entry {
                    Entry::Known(chat) => self.stage(&chat, true),
                    Entry::Foreign(_) => {
                        has_foreign = true;
                        Ok(())
                    }
                })?;
                true
            }
            Err(err) if err.kind() == ErrorKind::NotFound => false,
            Err(err) => return Err(err.into()),
        };
        let chats: Vec<_> = self.entries.into_values().collect();
        if had_split_archive || !chats.is_empty() {
            archive::write_index(store_dir, index_path, &chats, &[])?;
        }
        if has_foreign {
            // Keep the only copy of chats this build cannot import.
            warn!(path = %legacy_path.display(), "Kept chat archive with chats of unknown providers");
        } else if had_split_archive && let Err(err) = fs::remove_file(&legacy_path) {
            warn!(path = %legacy_path.display(), error = %err, "Failed to remove migrated chat archive");
        }
        Ok(chats)
    }
}

pub(super) fn read_chats(
    file: File,
    needs_counter: bool,
    mut accept: impl FnMut(Entry<StoredChat>) -> Result<(), AgentError>,
) -> Result<u64, AgentError> {
    let mut callback_error = None;
    let mut reader = serde_json::Deserializer::from_reader(BufReader::new(file));
    let counter = ChatFile {
        needs_counter,
        accept: |chat| accept(chat).inspect_err(|err| callback_error = Some(err.to_string())),
    }
    .deserialize(&mut reader);
    if let Some(err) = callback_error {
        return Err(std::io::Error::other(err).into());
    }
    let counter = counter?;
    reader.end()?;
    Ok(counter)
}

// Deserialize each chat separately so migration only allocates one archived transcript at a time.
struct ChatFile<F> {
    accept: F,
    needs_counter: bool,
}

impl<'de, F> DeserializeSeed<'de> for ChatFile<F>
where
    F: FnMut(Entry<StoredChat>) -> Result<(), AgentError>,
{
    type Value = u64;

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<u64, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de, F> Visitor<'de> for ChatFile<F>
where
    F: FnMut(Entry<StoredChat>) -> Result<(), AgentError>,
{
    type Value = u64;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a workspace chat file")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<u64, M::Error> {
        let mut accept = self.accept;
        let mut version = None;
        let mut has_chats = false;
        let mut counter = None;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "schema_version" if version.is_none() => version = Some(map.next_value::<u32>()?),
                "schema_version" => return Err(M::Error::duplicate_field("schema_version")),
                "chats" if !has_chats => {
                    map.next_value_seed(ChatList(&mut accept))?;
                    has_chats = true;
                }
                "chats" => return Err(M::Error::duplicate_field("chats")),
                "last_chat_number" if counter.is_none() => counter = Some(map.next_value::<u64>()?),
                "last_chat_number" => return Err(M::Error::duplicate_field("last_chat_number")),
                _ => {
                    map.next_value::<serde::de::IgnoredAny>()?;
                }
            }
        }
        let found = version.ok_or_else(|| M::Error::missing_field("schema_version"))?;
        if found != SCHEMA_VERSION {
            return Err(M::Error::custom(AgentError::UnsupportedSchema {
                found,
                expected: SCHEMA_VERSION,
            }));
        }
        if !has_chats {
            return Err(M::Error::missing_field("chats"));
        }
        if self.needs_counter {
            counter.ok_or_else(|| M::Error::missing_field("last_chat_number"))
        } else {
            Ok(0)
        }
    }
}

struct ChatList<F>(F);

impl<'de, F> DeserializeSeed<'de> for ChatList<F>
where
    F: FnMut(Entry<StoredChat>) -> Result<(), AgentError>,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de, F> Visitor<'de> for ChatList<F>
where
    F: FnMut(Entry<StoredChat>) -> Result<(), AgentError>,
{
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a sequence of stored chats")
    }

    fn visit_seq<S: SeqAccess<'de>>(mut self, mut seq: S) -> Result<(), S::Error> {
        while let Some(raw) = seq.next_element::<Box<serde_json::value::RawValue>>()? {
            let entry = parse_entry(raw).map_err(S::Error::custom)?;
            (self.0)(entry).map_err(S::Error::custom)?;
        }
        Ok(())
    }
}
