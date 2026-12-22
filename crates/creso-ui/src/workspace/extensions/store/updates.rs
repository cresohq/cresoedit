//! Decisions shared by the startup notice and Extensions rows.
use creso_extensions::addons::{AddonManifest, Incompatibility};

pub(super) fn offer(current: Option<&AddonManifest>, candidate: &AddonManifest) -> bool {
    candidate.compatible()
        && current.is_none_or(|old| old.id == candidate.id && old.version < candidate.version)
}

pub(super) fn reason(why: Incompatibility, available: bool) -> String {
    if available && why == Incompatibility::Retired {
        return "Replaced by a newer version. Install the current version from Extensions.".into();
    }
    let next = if available {
        "Install the current version from Extensions."
    } else {
        "No compatible version is available yet."
    };
    format!("{} {next}", why.message())
}

/// Inventory is ordered by ID. Include even those without a replacement.
pub(super) fn key(version: &str, broken: &[AddonManifest]) -> String {
    let mut key = version.to_owned();
    for manifest in broken {
        use std::fmt::Write as _;
        let _ = write!(key, "\n{}@{}", manifest.id, manifest.version);
    }
    key
}

/// Title and names of the "needs an update" dialog, or `None` when it must not open.
///
/// `busy` is set while an extension change or update batch still runs in any window: the
/// inventory it read is not final yet, so the decision waits for the batch to end.
pub(super) fn notice(
    key: &str,
    deferred: Option<&str>,
    shown: bool,
    busy: bool,
    names: &[&str],
) -> Option<(String, String)> {
    if busy || names.is_empty() || Some(key) == deferred || shown {
        return None;
    }
    let title = if names.len() == 1 {
        "1 extension needs an update".to_owned()
    } else {
        format!("{} extensions need an update", names.len())
    };
    Some((title, names.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest(version: &str, api: u32) -> serde_json::Result<AddonManifest> {
        serde_json::from_value(
            serde_json::json!({"id":"example.test","name":"Example","description":"","kind":"extension","version":version,"api_version":api}),
        )
    }
    #[test]
    fn only_a_runnable_upgrade_promises_a_replacement() -> serde_json::Result<()> {
        let old = manifest("1.0.0", 999)?;
        assert!(!offer(Some(&old), &manifest("1.0.0", 1)?));
        assert!(!offer(Some(&old), &manifest("2.0.0", 999)?));
        assert!(offer(Some(&old), &manifest("2.0.0", 1)?));
        let mut other = manifest("2.0.0", 1)?;
        other.id = "example.other".into();
        assert!(!offer(Some(&old), &other));
        for why in [
            Incompatibility::Retired,
            Incompatibility::NewerApi,
            Incompatibility::NewerEditor,
            Incompatibility::OlderApi,
        ] {
            assert!(reason(why, false).contains("No compatible"));
            assert!(!reason(why, false).contains("Install"));
            assert!(reason(why, true).contains("Install"));
        }
        Ok(())
    }
    #[test]
    fn later_covers_the_app_version_and_entire_broken_set() -> serde_json::Result<()> {
        let old = manifest("1.0.0", 999)?;
        let mut other = old.clone();
        other.id = "example.other".into();
        let broken = [old, other];
        let first = key("3.1", &broken);
        let names = ["Example", "Other"];
        assert!(notice(&first, None, false, false, &[]).is_none());
        assert!(notice(&first, Some(&first), false, false, &names).is_none());
        assert!(notice(&first, None, true, false, &names).is_none());
        assert_eq!(
            notice(&key("3.2", &broken), Some(&first), false, false, &names),
            Some((
                "2 extensions need an update".into(),
                "Example\nOther".into()
            ))
        );
        assert!(
            notice(
                &key("3.1", broken.get(..1).unwrap_or_default()),
                Some(&first),
                false,
                false,
                &["Example"]
            )
            .is_some()
        );
        Ok(())
    }
    #[test]
    fn a_running_batch_never_asks_for_extensions_it_still_updates() -> serde_json::Result<()> {
        let old = manifest("1.0.0", 999)?;
        let mut other = old.clone();
        other.id = "example.other".into();
        let all = key("3.7", &[old.clone(), other]);
        // Mid-batch: the first install finished, the rest still reads as incompatible, and the
        // smaller set no longer matches the saved "Later" key.
        let partial = key("3.7", &[old]);
        assert!(notice(&partial, Some(&all), false, true, &["Example"]).is_none());
        // The final inventory has nothing left to update.
        assert!(notice(&key("3.7", &[]), Some(&all), false, false, &[]).is_none());
        // An extension still incompatible after the batch is offered again.
        assert!(notice(&partial, Some(&all), false, false, &["Example"]).is_some());
        Ok(())
    }
}
