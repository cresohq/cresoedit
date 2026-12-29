//! Environment variables for agents.

use std::collections::BTreeMap;

use creso_core::child_env::UNSET;
use creso_core::search_path::enriched_path;

/// What makes the environment of this program the one in `wanted`, which comes from an editor.
/// Nothing when no editor said anything.
pub(super) fn difference(wanted: &[(String, String)]) -> Vec<(String, String)> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut own: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    // Agents get this one instead of the plain one.
    own.insert(
        String::from("PATH"),
        enriched_path().to_string_lossy().into_owned(),
    );
    between(&own, wanted)
}

fn between(own: &BTreeMap<String, String>, wanted: &[(String, String)]) -> Vec<(String, String)> {
    let added = wanted
        .iter()
        .filter(|(name, value)| own.get(name) != Some(value))
        .cloned();
    let known: std::collections::BTreeSet<&str> =
        wanted.iter().map(|(name, _)| name.as_str()).collect();
    let removed = own.keys().filter(|name| !known.contains(name.as_str()));
    added
        .chain(removed.map(|name| (name.clone(), UNSET.to_owned())))
        .collect()
}

/// Adds `more` to `variables`; the newer value of a name wins.
pub(super) fn put(variables: &mut Vec<(String, String)>, more: &[(String, String)]) {
    for (name, value) in more {
        match variables.iter_mut().find(|(known, _)| known == name) {
            Some((_, slot)) => slot.clone_from(value),
            None => variables.push((name.clone(), value.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{UNSET, between};

    #[test]
    fn an_agent_gets_the_environment_of_the_editor() {
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let own = [pair("A", "1"), pair("B", "2"), pair("ONLY_HERE", "x")];
        let wanted = [pair("A", "1"), pair("B", "3"), pair("ONLY_THERE", "y")];
        assert_eq!(
            between(&own.into_iter().collect(), &wanted),
            [
                pair("B", "3"),
                pair("ONLY_THERE", "y"),
                pair("ONLY_HERE", UNSET)
            ]
        );
    }
}
