use std::collections::BTreeMap;

pub(super) struct ShortcutAssignment {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) contexts: &'static [Option<&'static str>],
    pub(super) keys: Vec<String>,
}

/// Reports identical active bindings whose contexts can receive the same shortcut.
pub(super) fn shortcut_conflicts(
    assignments: &[ShortcutAssignment],
) -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut conflicts = BTreeMap::<_, Vec<_>>::new();
    for (index, first) in assignments.iter().enumerate() {
        if first.keys.is_empty() {
            continue;
        }
        for second in assignments.iter().skip(index + 1) {
            if first.id != second.id
                && first.keys == second.keys
                && first.contexts.iter().any(|first| {
                    second
                        .contexts
                        .iter()
                        .any(|second| first.is_none() || second.is_none() || first == second)
                })
            {
                conflicts.entry(first.id).or_default().push(second.label);
                conflicts.entry(second.id).or_default().push(first.label);
            }
        }
    }
    conflicts
}

#[cfg(test)]
mod tests {
    use super::{ShortcutAssignment, shortcut_conflicts};

    const EDITOR: &[Option<&str>] = &[Some("editor")];
    const GLOBAL: &[Option<&str>] = &[None, Some("editor")];
    const SIDEBAR: &[Option<&str>] = &[Some("sidebar")];

    fn assignment(
        id: &'static str,
        contexts: &'static [Option<&'static str>],
        keys: &[&str],
    ) -> ShortcutAssignment {
        ShortcutAssignment {
            id,
            label: id,
            contexts,
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
        }
    }

    #[test]
    fn detects_collisions_with_global_and_shared_contexts() {
        let conflicts = shortcut_conflicts(&[
            assignment("global", GLOBAL, &["cmd-k"]),
            assignment("format", EDITOR, &["cmd-k"]),
            assignment("find", EDITOR, &["cmd-k"]),
            assignment("reveal", SIDEBAR, &["cmd-k"]),
        ]);

        assert_eq!(
            conflicts.get("global"),
            Some(&vec!["format", "find", "reveal"])
        );
        assert_eq!(conflicts.get("format"), Some(&vec!["global", "find"]));
        assert_eq!(conflicts.get("find"), Some(&vec!["global", "format"]));
        assert_eq!(conflicts.get("reveal"), Some(&vec!["global"]));
    }

    #[test]
    fn ignores_unbound_actions_and_distinct_key_sequences() {
        assert!(
            shortcut_conflicts(&[
                assignment("format", EDITOR, &[]),
                assignment("find", GLOBAL, &[]),
                assignment("replace", EDITOR, &["cmd-k", "cmd-r"]),
                assignment("open", GLOBAL, &["cmd-k"]),
            ])
            .is_empty()
        );
    }
}
