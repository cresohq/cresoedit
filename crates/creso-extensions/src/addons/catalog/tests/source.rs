//! Community catalog entries that record their source repository and commit.

use serde_json::{Value, json};

use super::super::{AddonError, CatalogSource, Release};
use super::{MAC, check, reasons};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn extension(id: &str, source: Option<Value>) -> Value {
    let mut entry = json!({
        "manifest": {
            "id": id, "version": "1.0.0", "kind": "extension", "api_version": 1,
            "name": "Reverse", "description": "", "platform": MAC,
            "commands": [{"id": "reverse", "label": "Reverse"}]
        },
        "sha256": "a".repeat(64)
    });
    if let (Some(source), Some(object)) = (source, entry.as_object_mut()) {
        object.insert("source".to_owned(), source);
    }
    entry
}

fn source(repository: &str, commit: &str, author: &str) -> Value {
    json!({"repository": repository, "commit": commit, "author": author})
}

fn verify_one(entry: &Value) -> Result<(Vec<Release>, Vec<String>), AddonError> {
    let verified = check(
        &json!({"schema": 1, "releases": [], "extensions": [entry]}),
        MAC,
    )?;
    let reasons = reasons(&verified);
    Ok((verified.releases, reasons))
}

#[test]
fn community_entries_keep_their_source() -> Result<(), AddonError> {
    let entry = extension(
        "jane.reverse",
        Some(source(
            "https://github.com/jane/creso-reverse",
            COMMIT,
            "Jane Doe",
        )),
    );
    let (releases, rejected) = verify_one(&entry)?;
    assert!(rejected.is_empty(), "{rejected:?}");
    let [release] = releases.as_slice() else {
        return Err(AddonError::Invalid("expected one release"));
    };
    assert!(release.is_community());
    let expected = CatalogSource {
        repository: "https://github.com/jane/creso-reverse".to_owned(),
        commit: COMMIT.to_owned(),
        author: "Jane Doe".to_owned(),
    };
    assert_eq!(release.source.as_ref(), Some(&expected));
    assert_eq!(
        expected.url(),
        format!("https://github.com/jane/creso-reverse/tree/{COMMIT}")
    );
    Ok(())
}

#[test]
fn own_extensions_have_no_source_and_are_not_community() -> Result<(), AddonError> {
    let (releases, rejected) = verify_one(&extension("creso.reverse", None))?;
    assert!(rejected.is_empty(), "{rejected:?}");
    assert!(
        releases
            .iter()
            .all(|release| !release.is_community() && release.source.is_none())
    );
    Ok(())
}

#[test]
fn reserved_ids_cannot_claim_a_community_source() -> Result<(), AddonError> {
    let entry = extension(
        "creso.reverse",
        Some(source(
            "https://github.com/jane/creso-reverse",
            COMMIT,
            "Jane",
        )),
    );
    let (releases, rejected) = verify_one(&entry)?;
    assert!(releases.is_empty());
    assert_eq!(rejected.len(), 1);
    Ok(())
}

#[test]
fn invalid_sources_skip_only_their_entry() -> Result<(), AddonError> {
    let invalid = [
        source("http://github.com/jane/reverse", COMMIT, "Jane"),
        source("https://gitlab.com/jane/reverse", COMMIT, "Jane"),
        source("https://github.com/jane", COMMIT, "Jane"),
        source("https://github.com/jane/reverse/extra", COMMIT, "Jane"),
        source("https://github.com/jane/../reverse", COMMIT, "Jane"),
        source("https://github.com/jane/reverse", "main", "Jane"),
        source(
            "https://github.com/jane/reverse",
            &COMMIT.to_uppercase(),
            "Jane",
        ),
        source("https://github.com/jane/reverse", COMMIT, " "),
        source("https://github.com/jane/reverse", COMMIT, "Jane\nDoe"),
        source("https://github.com/jane/reverse", COMMIT, &"x".repeat(101)),
        json!({"repository": "https://github.com/jane/reverse", "commit": COMMIT}),
    ];
    for source in invalid {
        let valid = extension("jane.valid", None);
        let entry = extension("jane.reverse", Some(source.clone()));
        let verified = check(
            &json!({"schema": 1, "releases": [], "extensions": [entry, valid]}),
            MAC,
        )?;
        assert_eq!(reasons(&verified).len(), 1, "{source}");
        let ids: Vec<_> = verified
            .releases
            .iter()
            .map(|r| r.manifest.id.as_str())
            .collect();
        assert_eq!(ids, ["jane.valid"], "{source}");
    }
    Ok(())
}

#[test]
fn platform_packages_share_the_source() -> Result<(), AddonError> {
    let mut entry = extension(
        "jane.reverse",
        Some(source(
            "https://github.com/jane/reverse.git",
            COMMIT,
            "Jane",
        )),
    );
    if let Some(object) = entry.as_object_mut() {
        object.insert(
            "packages".to_owned(),
            json!({"linux-x86_64": {"sha256": "b".repeat(64)}}),
        );
    }
    let verified = check(
        &json!({"schema": 1, "releases": [], "extensions": [entry]}),
        "linux-x86_64",
    )?;
    let source = verified
        .releases
        .first()
        .and_then(|release| release.source.as_ref());
    assert_eq!(
        source.map(CatalogSource::url),
        Some(format!("https://github.com/jane/reverse/tree/{COMMIT}"))
    );
    Ok(())
}
