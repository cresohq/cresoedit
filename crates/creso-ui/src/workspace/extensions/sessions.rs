//! What happens to running extension sessions when the add-on inventory changes.

use std::collections::HashSet;
use std::sync::Arc;

use creso_extensions::addons::{AddonRuntime, InstalledAddon};

use crate::workspace::CresoWorkspace;

/// Ids of the `previous` add-ons that no longer run the same build in `current`: turned off,
/// removed, updated or rebuilt.
fn ended(previous: &[InstalledAddon], current: &[InstalledAddon]) -> HashSet<String> {
    previous
        .iter()
        .filter(|old| {
            !current
                .iter()
                .any(|new| new.manifest.id == old.manifest.id && old.continues_as(new))
        })
        .map(|old| old.manifest.id.clone())
        .collect()
}

/// Connects the runtimes of the new inventory to this window's sessions. Ends the sessions of
/// `previous` add-ons that changed and returns their ids; every other one keeps running and may
/// start again after a crash.
pub(super) fn reconcile(ws: &CresoWorkspace, previous: &[InstalledAddon]) -> HashSet<String> {
    let sessions = &ws.extensions.sessions;
    let installed = ws.extensions.addons.installed();
    let ended = ended(previous, installed);
    for old in previous {
        if ended.contains(&old.manifest.id) {
            sessions.stop_extension(&old.manifest.id);
        } else {
            sessions.forget_failures(&old.manifest.id);
        }
    }
    for addon in installed {
        if let Some(AddonRuntime::Extension(runtime)) = &addon.runtime {
            runtime.attach(ws.window_id.as_u64(), Arc::clone(sessions));
        }
    }
    ended
}

#[cfg(test)]
mod tests {
    use super::{InstalledAddon, ended};

    fn addon(id: &str, version: &str, enabled: bool) -> Result<InstalledAddon, serde_json::Error> {
        Ok(InstalledAddon {
            manifest: serde_json::from_value(serde_json::json!({
                "id": id, "name": "A", "description": "A", "version": version,
                "api_version": 1, "kind": "extension"
            }))?,
            enabled,
            runtime: None,
            development: None,
            source: None,
            build: None,
        })
    }

    #[test]
    fn only_unchanged_enabled_extensions_keep_their_session() -> Result<(), serde_json::Error> {
        let previous = [
            addon("a.same", "1.0.0", true)?,
            addon("a.updated", "1.0.0", true)?,
            addon("a.disabled", "1.0.0", true)?,
            addon("a.removed", "1.0.0", true)?,
        ];
        let current = [
            addon("a.same", "1.0.0", true)?,
            addon("a.updated", "1.1.0", true)?,
            addon("a.disabled", "1.0.0", false)?,
            addon("a.new", "1.0.0", true)?,
        ];
        let mut ended: Vec<_> = ended(&previous, &current).into_iter().collect();
        ended.sort();
        assert_eq!(ended, ["a.disabled", "a.removed", "a.updated"]);
        Ok(())
    }
}
