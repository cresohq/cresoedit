//! Chats and archive entries of providers this build does not know.
//!
//! A newer build may store chats of providers an older one cannot read. They stay on disk
//! exactly as written and are skipped in the UI, so opening an older build never drops them.

use std::borrow::Cow;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::value::RawValue;

use crate::ProviderId;

/// Verbatim chats of unknown providers, shared with persistence snapshots without copying.
pub(super) type ForeignChats = Arc<Vec<Box<RawValue>>>;

/// Returns whether both lists hold the same verbatim entries.
pub(super) fn same(a: &[Box<RawValue>], b: &[Box<RawValue>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.get() == b.get())
}

/// An entry read from a chat file or archive index.
pub(super) enum Entry<T> {
    /// An entry this build can show.
    Known(T),
    /// An entry of an unknown provider, kept verbatim.
    Foreign(Box<RawValue>),
}

/// Parses one stored entry, keeping it verbatim when it belongs to an unknown provider.
///
/// # Errors
///
/// Returns the parse error of entries that are broken for any other reason.
pub(super) fn parse_entry<T: DeserializeOwned>(
    raw: Box<RawValue>,
) -> Result<Entry<T>, serde_json::Error> {
    match serde_json::from_str(raw.get()) {
        Ok(entry) => Ok(Entry::Known(entry)),
        Err(_) if has_unknown_provider(&raw) => Ok(Entry::Foreign(raw)),
        Err(err) => Err(err),
    }
}

fn has_unknown_provider(raw: &RawValue) -> bool {
    #[derive(Deserialize)]
    struct ProviderOnly<'a> {
        #[serde(borrow)]
        provider: Option<Cow<'a, str>>,
    }
    serde_json::from_str::<ProviderOnly<'_>>(raw.get())
        .ok()
        .and_then(|entry| entry.provider)
        .is_some_and(|provider| ProviderId::from_stored_key(&provider).is_none())
}

/// Serializes known entries followed by the verbatim foreign ones as one JSON array.
pub(super) struct WithForeign<'a, T> {
    pub(super) known: &'a [T],
    pub(super) foreign: &'a [Box<RawValue>],
}

impl<T: Serialize> Serialize for WithForeign<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.known.len() + self.foreign.len()))?;
        for entry in self.known {
            seq.serialize_element(entry)?;
        }
        for entry in self.foreign {
            seq.serialize_element(entry)?;
        }
        seq.end()
    }
}
