//! What Quick Open (`>Workspace Profile`) offers.

use creso_core::workspace_profiles::WorkspaceProfile;

/// Something the user can pick from Quick Open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProfileChoice {
    /// Switch to the profile with this id, or to no profile (`None`).
    Switch(Option<String>),
    /// Open Settings → Workspace Profiles (save the current setup, rename, update, remove).
    Manage,
}

/// Label prefix of every entry.
const PREFIX: creso_i18n::Key = tr_key!("app.choices.workspace_profile");

/// Label of the "no profile" choice.
pub(crate) const NONE_LABEL: creso_i18n::Key = tr_key!("app.choices.none_keep_the_current_setup");

/// Quick Open entries whose label contains every word of `filter` (the text after `>`); the
/// window's profile is marked with `✓`.
pub(crate) fn quick_open_entries(
    profiles: &[WorkspaceProfile],
    active: Option<&str>,
    filter: &str,
) -> Vec<(String, ProfileChoice)> {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    let mark = |is_active: bool| if is_active { "✓ " } else { "" };
    let switch = profiles.iter().map(|profile| {
        let is_active = active == Some(profile.id.as_str());
        (
            tr!(
                "app.choices.use_2",
                prefix = PREFIX.text(),
                is_active = mark(is_active),
                profile = profile.name
            ),
            ProfileChoice::Switch(Some(profile.id.clone())),
        )
    });
    let none = (!profiles.is_empty()).then(|| {
        (
            tr!(
                "app.choices.use",
                prefix = PREFIX.text(),
                is_none = mark(active.is_none()),
                none_label = NONE_LABEL.text()
            ),
            ProfileChoice::Switch(None),
        )
    });
    let manage = (
        tr!(
            "app.choices.save_or_manage_profiles",
            prefix = PREFIX.text()
        ),
        ProfileChoice::Manage,
    );
    switch
        .chain(none)
        .chain(std::iter::once(manage))
        .filter(|(label, _)| {
            let label = label.to_lowercase();
            words.iter().all(|word| label.contains(word.as_str()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use creso_core::workspace_profiles::ProfileSettings;

    use super::*;

    fn profile(id: &str, name: &str) -> WorkspaceProfile {
        WorkspaceProfile {
            id: id.into(),
            name: name.into(),
            settings: ProfileSettings::default(),
        }
    }

    #[test]
    fn without_profiles_only_manage_is_offered() {
        let entries = quick_open_entries(&[], None, "");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries.first().map(|e| &e.1), Some(&ProfileChoice::Manage));
    }

    #[test]
    fn marks_the_active_profile_and_filters_by_words() {
        let profiles = [profile("a", "Writing"), profile("b", "Review")];
        let entries = quick_open_entries(&profiles, Some("b"), "");
        let labels: Vec<&str> = entries.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Workspace Profile: Use Writing",
                "Workspace Profile: ✓ Use Review",
                "Workspace Profile: Use None (keep the current setup)",
                "Workspace Profile: Save or Manage Profiles…",
            ]
        );

        let filtered = quick_open_entries(&profiles, None, "profile writ");
        assert_eq!(
            filtered,
            [(
                "Workspace Profile: Use Writing".to_owned(),
                ProfileChoice::Switch(Some("a".into()))
            )]
        );
        let none = quick_open_entries(&profiles, None, "none");
        assert_eq!(
            none.first().map(|e| &e.1),
            Some(&ProfileChoice::Switch(None))
        );
        assert!(none.first().is_some_and(|e| e.0.contains('✓')));
    }
}
