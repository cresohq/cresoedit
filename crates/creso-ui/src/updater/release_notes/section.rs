//! Finds the notes of the versions in `CHANGELOG.md` that are new to the user.

/// Major, minor, and patch number of a release.
pub(super) type Version = (u64, u64, u64);

pub(super) fn release_version(version: &str) -> Option<Version> {
    let (major, rest) = version.split_once('.')?;
    let (minor, patch) = rest.split_once('.')?;
    Some((
        major.parse().ok()?,
        minor.parse().ok()?,
        patch.parse().ok()?,
    ))
}

/// The notes of every version after `previous` up to `current`, the oldest first, so that they read
/// in the order things changed. Only those of `current` when `previous` is not known. Several
/// versions have their number as a heading. Empty when the changelog has none of them.
pub(super) fn notes_since(changelog: &str, previous: Option<Version>, current: Version) -> String {
    let mut sections: Vec<_> = changelog
        .split("\n## ")
        .skip(1)
        .filter_map(|section| {
            let (heading, body) = section.split_once('\n')?;
            let (heading, body) = (heading.trim(), body.trim());
            let version = release_version(heading)?;
            let is_new = previous.map_or(version == current, |previous| {
                previous < version && version <= current
            });
            (is_new && !body.is_empty()).then_some((version, heading, body))
        })
        .collect();
    sections.sort_unstable_by_key(|(version, ..)| *version);
    if let [(_, _, body)] = sections.as_slice() {
        return (*body).to_owned();
    }
    let sections: Vec<_> = sections
        .into_iter()
        .map(|(_, heading, body)| format!("# {heading}\n\n{body}"))
        .collect();
    sections.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::notes_since;

    const CHANGELOG: &str = "# Changelog\n\nIntro\n\n## Unreleased\n\n- Future\n\n\
                             ## 1.10.0\n\n- Ten\n\n\
                             ## 1.9.1\n\n### Editor\n\n- **Fixed** tabs.\n\n\
                             ## 1.9.0\n\n- Nine\n\n## 1.8.0\n\n";

    #[test]
    fn everything_since_the_last_used_version_shows_oldest_first() {
        let fix = "### Editor\n\n- **Fixed** tabs.";
        let all = format!("# 1.9.0\n\n- Nine\n\n# 1.9.1\n\n{fix}\n\n# 1.10.0\n\n- Ten");
        for (previous, current, notes) in [
            (Some((1, 7, 0)), (1, 10, 0), all.as_str()),
            // One version needs no heading: the dialog names it.
            (Some((1, 9, 0)), (1, 9, 1), fix),
            (Some((1, 9, 1)), (1, 10, 0), "- Ten"),
            // Nobody knows what was used before.
            (None, (1, 9, 1), fix),
            // Not in the changelog, or nothing written there.
            (None, (1, 9, 2), ""),
            (None, (1, 8, 0), ""),
        ] {
            assert_eq!(
                notes_since(CHANGELOG, previous, current),
                notes,
                "{previous:?} to {current:?}"
            );
        }
    }
}
