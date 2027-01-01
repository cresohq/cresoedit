//! Search of the extensions and languages lists: words match name, ID, or description, and
//! `id:` keeps only entries whose name or ID equals the value.

pub(in crate::workspace::extensions) use crate::settings_modal::section::settings_query_matches as matches_query;

pub(super) fn matches(query: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        word.strip_prefix("id:")
            .map_or_else(|| matches_query(word, fields), |id| matches_id(id, fields))
    })
}

/// Whether the name or ID (the first two fields) equals `id`, ignoring ASCII case.
fn matches_id(id: &str, fields: &[&str]) -> bool {
    fields
        .iter()
        .take(2)
        .any(|field| field.eq_ignore_ascii_case(id))
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn words_match_names_and_file_endings() {
        assert!(matches(".py", &["Python", "python", ".py, .pyi"]));
        assert!(matches("", &["Python"]));
        assert!(!matches("python wrong", &["Python"]));
    }

    #[test]
    fn id_matches_only_the_exact_name_or_id() {
        assert!(matches("id:c", &["C", "c", ".c, .h"]));
        assert!(!matches("id:c", &["CSS", "css", ".css"]));
        assert!(!matches(
            "id:c",
            &["JavaScript", "javascript", ".js, .cjs", "c"]
        ));
        assert!(matches("id:rust", &["Rust", "rust"]));
    }
}
