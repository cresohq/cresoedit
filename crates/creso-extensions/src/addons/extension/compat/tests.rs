use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creso_extension_api::dialog::{self, Answer, Dialog};
use creso_extension_api::extension::{Secret, Selection, Target};
use creso_extension_api::protocol::{Action, Response};
use serde_json::{Value, json};

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A request and reply pair recorded from an extension of one API version.
struct Recorded {
    request: Value,
    response: Value,
}

impl Recorded {
    fn load(version: u32, name: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let path = fixtures(version).join(format!("{name}.json"));
        let mut pair: BTreeMap<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        let mut take = |key: &str| {
            pair.remove(key)
                .ok_or_else(|| format!("{}: missing `{key}`", path.display()))
        };
        Ok(Self {
            request: take("request")?,
            response: take("response")?,
        })
    }
}

/// Checks that the host sends exactly the recorded request and answers with the recorded reply.
impl Transport for &Recorded {
    fn exchange<T: DeserializeOwned>(self, request: &impl Serialize) -> Result<T, ExtensionError> {
        let sent = serde_json::to_value(request).map_err(ExtensionError::Request)?;
        assert_eq!(sent, self.request, "request differs from the recording");
        serde_json::from_value(self.response.clone()).map_err(|_| ExtensionError::InvalidResponse)
    }
}

fn fixtures(version: u32) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/addons/extension/compat/fixtures")
        .join(format!("v{version}"))
}

/// Runs the recorded pair through the adapter of `version`.
fn replay(
    version: u32,
    name: &str,
    event: Event,
    settings: Settings,
) -> Result<Effect, Box<dyn std::error::Error>> {
    let recorded = Recorded::load(version, name)?;
    let protocol = Protocol::negotiate(version).ok_or("unsupported version")?;
    Ok(protocol.call(event, settings, &recorded)?)
}

#[test]
fn version_1_recordings_round_trip() -> TestResult {
    let mut settings = Settings::new();
    settings.insert("limit", json!(3));
    let command = Event::Command {
        id: "upper".into(),
        selection: Some(Selection {
            language: "rust".into(),
            text: "hello".into(),
        }),
        target: Some(Target {
            path: "/project/src/main.rs".into(),
            is_folder: false,
        }),
        item: None,
        file: None,
    };
    let effect = replay(1, "command", command, settings)?;
    assert!(matches!(effect, Effect::ReplaceSelection { text } if text == "HELLO"));

    let count = Event::Command {
        id: "count".into(),
        selection: None,
        target: None,
        item: None,
        file: None,
    };
    let effect = replay(1, "status", count, Settings::new())?;
    assert!(matches!(effect, Effect::Status { label } if label == "42 words"));

    let values = BTreeMap::from([
        ("name".into(), json!("notes")),
        ("public".into(), json!(true)),
    ]);
    let answer = Event::Answer {
        command: "rename".into(),
        answer: Answer {
            token: "step-1".into(),
            response: dialog::Response::Submitted { values },
        },
    };
    let effect = replay(1, "answer", answer, Settings::new())?;
    let Effect::Dialog {
        dialog: Dialog::Notification(notification),
    } = effect
    else {
        return Err("expected a notification".into());
    };
    assert_eq!(notification.token.as_deref(), Some("step-2"));
    assert_eq!(notification.level, dialog::Level::Warning);
    assert_eq!(notification.buttons.len(), 1);

    let list = Event::Documents {
        action: Action::List {
            parent: None,
            query: "guide".into(),
            page: 1,
        },
        secret: Some(Secret::new("token-123".into())),
    };
    let effect = replay(1, "documents", list, Settings::new())?;
    assert!(matches!(
        effect,
        Effect::Documents { response: Response::List { items, has_more: false } }
            if items.len() == 1 && items.first().is_some_and(|item| item.id == "guide")
    ));

    let save = Event::Documents {
        action: Action::Save {
            id: "guide".into(),
            revision: "r1".into(),
            text: "# Guide\n".into(),
        },
        secret: None,
    };
    let effect = replay(1, "save_error", save, Settings::new())?;
    assert!(matches!(effect, Effect::Error { message } if message == "The guide is read-only"));
    Ok(())
}

#[test]
fn every_supported_version_has_an_adapter_and_recordings() -> TestResult {
    assert_eq!(*SUPPORTED_EXTENSION_APIS.end(), VERSION);
    let expected_oldest = VERSION.saturating_sub(1).max(FIRST_STABLE_EXTENSION_API);
    assert_eq!(OLDEST_EXTENSION_API, expected_oldest);
    assert!(SUPPORTED_EXTENSION_APIS.clone().count() <= 2);
    for version in SUPPORTED_EXTENSION_APIS {
        let protocol = Protocol::negotiate(version)
            .ok_or_else(|| format!("API {version} is supported but has no adapter"))?;
        assert_eq!(protocol.api_version(), version);
        let recordings = std::fs::read_dir(fixtures(version))
            .map_err(|error| format!("API {version} has no recordings: {error}"))?;
        assert!(recordings.count() > 0, "API {version} has no recordings");
    }
    assert!(Protocol::negotiate(OLDEST_EXTENSION_API - 1).is_none());
    assert!(Protocol::negotiate(VERSION + 1).is_none());
    Ok(())
}

#[test]
fn unsupported_versions_explain_which_side_is_too_old() {
    let message = |version| match protocol(version) {
        Err(ExtensionError::Incompatible(message)) => message,
        other => format!("{other:?}"),
    };
    assert!(message(VERSION + 1).contains("needs a newer CresoEdit"));
    assert!(message(OLDEST_EXTENSION_API - 1).contains("no longer supports"));
    assert_eq!(protocol(VERSION).ok(), Some(Protocol::Current));
}

#[test]
fn a_reply_in_another_version_is_rejected() {
    let recorded = Recorded {
        request: json!({"api_version": VERSION, "payload": {"type": "command", "id": "x", "selection": null}}),
        response: json!({"api_version": VERSION + 1, "payload": {"type": "none"}}),
    };
    let event = Event::Command {
        id: "x".into(),
        selection: None,
        target: None,
        item: None,
        file: None,
    };
    let result = Protocol::Current.call(event, Settings::new(), &recorded);
    assert!(matches!(result, Err(ExtensionError::Incompatible(_))));
}

/// Removes doc-comment text, so only the wire shape is pinned, and sorts the keys: other
/// workspace crates can turn on `serde_json/preserve_order`.
fn wire_shape(value: &mut Value) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = std::mem::take(map)
                .into_iter()
                // Doc text is a string; a field named `title` has an object schema.
                .filter(|(key, entry)| {
                    !(entry.is_string() && (key == "description" || key == "title"))
                })
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            for (key, mut entry) in entries {
                wire_shape(&mut entry);
                map.insert(key, entry);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(wire_shape),
        _ => {}
    }
}

/// A change to a protocol type must be a conscious decision: an additive change (new optional
/// field, new event or effect) keeps the version, a breaking one bumps it and updates all first-party extensions.
/// Either way, regenerate the snapshot with `CRESO_UPDATE_EXTENSION_SCHEMA=1`.
#[test]
fn protocol_schema_matches_the_snapshot() -> TestResult {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addons/extension/compat/schema.json");
    let mut current = creso_extension_api::extension::schema();
    wire_shape(&mut current);
    let encoded = serde_json::to_string_pretty(&current)? + "\n";
    if std::env::var_os("CRESO_UPDATE_EXTENSION_SCHEMA").is_some() {
        std::fs::write(&path, encoded)?;
        return Ok(());
    }
    let pinned = std::fs::read_to_string(&path)?;
    assert!(
        pinned == encoded,
        "The extension or session protocol changed. Follow \"Compatibility\" in docs/extension-api.md \
         (bump the affected VERSION and update all extensions for breaking changes), then \
         run this test with CRESO_UPDATE_EXTENSION_SCHEMA=1."
    );
    Ok(())
}
