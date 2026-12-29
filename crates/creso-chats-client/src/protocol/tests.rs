//! Every kind of command, answer, and change is JSON, and stays the JSON it is.
//!
//! The examples are saved in `examples/`. After an intended change of the protocol, write them
//! again with `CRESO_UPDATE_PROTOCOL=1 cargo test -p creso-chats-client protocol`.

mod changes;
mod commands;
mod computer;
mod editor;

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

type TestResult = Result<(), Box<dyn Error>>;

/// Compares `examples` with the saved ones in `file`, in both directions. `kinds` are the names
/// of all kinds there are: each needs an example.
fn check<T: Serialize + DeserializeOwned>(
    file: &str,
    examples: &[T],
    kinds: &[&str],
) -> TestResult {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/protocol/examples")
        .join(file);
    let mut values = BTreeMap::new();
    for example in examples {
        let value = serde_json::to_value(example)?;
        values
            .entry(kind(&value))
            .or_insert_with(Vec::new)
            .push(value);
    }
    let known: Vec<_> = values.keys().map(String::as_str).collect();
    let mut kinds = kinds.to_vec();
    kinds.sort_unstable();
    assert_eq!(known, kinds, "{file}: every kind has an example");
    if std::env::var_os("CRESO_UPDATE_PROTOCOL").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&values)? + "\n")?;
    }
    let text = std::fs::read_to_string(&path)?;
    let saved: BTreeMap<String, Vec<Value>> = serde_json::from_str(&text)?;
    for (kind, value) in &values {
        assert_eq!(saved.get(kind), Some(value), "{file}: {kind}");
        for value in value {
            let read: T = serde_json::from_value(value.clone())?;
            assert_eq!(
                &serde_json::to_value(&read)?,
                value,
                "{file}: {kind} read again"
            );
        }
    }
    assert_eq!(
        saved.len(),
        values.len(),
        "{file}: no example of a kind that is gone"
    );
    Ok(())
}

/// The name of the variant `value` is.
fn kind(value: &Value) -> String {
    match value {
        Value::String(name) => name.clone(),
        Value::Object(fields) => fields.keys().next().cloned().unwrap_or_default(),
        _ => String::new(),
    }
}

/// Lists the names of all variants of an enum as JSON has them. A new variant does not compile
/// until it is added here, and then lacks its example.
macro_rules! kinds {
    ($enum:ident: $($variant:ident)*) => {{
        // Never called: it only makes the compiler compare the list with the enum.
        const fn _all(value: &$enum) {
            match value {
                $($enum::$variant { .. } => {})*
            }
        }
        [$(stringify!($variant)),*].map(super::json_name)
    }};
}
use kinds;

/// `OpenProject` as `open_project`.
fn json_name(variant: &str) -> String {
    let mut name = String::new();
    for letter in variant.chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push('_');
        }
        name.extend(letter.to_lowercase());
    }
    name
}

fn names(kinds: &[String]) -> Vec<&str> {
    kinds.iter().map(String::as_str).collect()
}
