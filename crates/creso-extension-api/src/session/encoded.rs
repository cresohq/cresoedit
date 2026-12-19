//! Reply values that are already JSON text, so large answers skip the [`serde_json::Value`] tree.

use serde::Serialize;
use serde_json::value::RawValue;

/// A reply value encoded as JSON once, straight from a typed value.
///
/// Building a [`serde_json::Value`] for a large answer (a page of grid rows, for example)
/// allocates a map per object and costs several times as much as encoding the typed value
/// directly. The host reads both kinds of reply the same way.
#[derive(Debug, Clone)]
pub struct Encoded(Box<RawValue>);

impl Encoded {
    /// Encodes `value`.
    ///
    /// # Errors
    /// Fails when `value` cannot be represented as JSON (for example a map with non-string
    /// keys).
    pub fn new(value: &(impl Serialize + ?Sized)) -> Result<Self, serde_json::Error> {
        serde_json::value::to_raw_value(value).map(Self)
    }

    /// The JSON text.
    pub fn get(&self) -> &str {
        self.0.get()
    }

    pub(super) fn raw(&self) -> &RawValue {
        &self.0
    }
}

impl PartialEq for Encoded {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl Eq for Encoded {}

/// The wire shape of [`super::ExtensionMessage::Result`] with an encoded value.
#[derive(Serialize)]
#[serde(tag = "type", rename = "result")]
pub(super) struct EncodedResult<'a> {
    pub(super) id: u64,
    pub(super) value: &'a RawValue,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::session::ExtensionMessage;

    #[test]
    fn an_encoded_result_reads_like_a_value_result() -> Result<(), serde_json::Error> {
        let value = json!({"rows": [{"cells": [{"text": "00"}]}], "header": null});
        let encoded = Encoded::new(&value)?;
        let line = serde_json::to_string(&EncodedResult {
            id: 7,
            value: encoded.raw(),
        })?;
        let read: ExtensionMessage = serde_json::from_str(&line)?;
        assert_eq!(read, ExtensionMessage::Result { id: 7, value });
        Ok(())
    }

    #[test]
    fn encoded_values_compare_by_text() -> Result<(), serde_json::Error> {
        assert_eq!(Encoded::new(&[1, 2])?, Encoded::new(&vec![1, 2])?);
        assert_ne!(Encoded::new(&1)?, Encoded::new(&2)?);
        assert_eq!(Encoded::new("a")?.get(), "\"a\"");
        Ok(())
    }
}
