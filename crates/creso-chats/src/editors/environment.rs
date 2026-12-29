//! Environment variables for agents.

use std::collections::BTreeMap;

use creso_core::child_env::{UNSET, is_private, is_same_name};
use creso_core::search_path::enriched_path;

/// What makes the environment of this program the one in `wanted`, which comes from an editor.
/// Nothing when no editor said anything.
pub(super) fn difference(wanted: &[(String, String)]) -> Vec<(String, String)> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let own = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
    let mut own: Vec<_> = own
        .filter(|(name, _)| !is_same_name(name, "PATH"))
        .collect();
    // Agents get this one instead of the plain one.
    let path = enriched_path().to_string_lossy().into_owned();
    own.push((String::from("PATH"), path));
    between(&own, wanted)
}

fn between(own: &[(String, String)], wanted: &[(String, String)]) -> Vec<(String, String)> {
    // The start of each program has its own values of these, and no agent gets them.
    let own: BTreeMap<_, _> = by_name(own).collect();
    let wanted: BTreeMap<_, _> = by_name(wanted).collect();
    let added = wanted
        .iter()
        .filter(|(key, (_, value))| own.get(*key).is_none_or(|(_, own)| own != value))
        .map(|(_, (name, value))| ((*name).clone(), (*value).clone()));
    let removed = own.iter().filter(|(key, _)| !wanted.contains_key(*key));
    added
        .chain(removed.map(|(_, (name, _))| ((*name).clone(), UNSET.to_owned())))
        .collect()
}

/// The variables agents may get, by what makes their names the same.
fn by_name(variables: &[(String, String)]) -> impl Iterator<Item = (String, (&String, &String))> {
    let public = variables.iter().filter(|(name, _)| !is_private(name));
    public.map(|(name, value)| {
        let key = if cfg!(windows) {
            name.to_uppercase()
        } else {
            name.clone()
        };
        (key, (name, value))
    })
}

/// Adds `more` to `variables`; the newer value of a name wins.
pub(super) fn put(variables: &mut Vec<(String, String)>, more: &[(String, String)]) {
    for (name, value) in more {
        match variables
            .iter_mut()
            .find(|(known, _)| is_same_name(known, name))
        {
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
        let own = [
            pair("A", "1"),
            pair("B", "2"),
            pair("ONLY_HERE", "x"),
            // Both run from an AppImage, which each start mounts somewhere else.
            pair("APPDIR", "/tmp/one"),
        ];
        let wanted = [
            pair("A", "1"),
            pair("B", "3"),
            pair("ONLY_THERE", "y"),
            pair("APPDIR", "/tmp/two"),
            pair("ARGV0", "cresoedit"),
            pair("DESKTOP_STARTUP_ID", "z"),
        ];
        assert_eq!(
            between(&own, &wanted),
            [
                pair("B", "3"),
                pair("ONLY_THERE", "y"),
                pair("ONLY_HERE", UNSET)
            ]
        );
    }

    /// Windows calls it `Path`, and Git Bash `PATH`.
    #[test]
    #[cfg(windows)]
    fn upper_and_lower_case_are_the_same_on_windows() {
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let own = [pair("Path", "a"), pair("Temp", "t")];
        let wanted = [pair("PATH", "b"), pair("TEMP", "t")];
        assert_eq!(between(&own, &wanted), [pair("PATH", "b")]);
    }
}
