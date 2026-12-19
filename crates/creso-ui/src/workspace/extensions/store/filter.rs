//! Extensions search: words match name, ID, or description; `type:` filters by kind, and
//! `id:` keeps only entries whose name or ID equals the value.

pub(in crate::workspace::extensions) fn matches_query(query: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        fields
            .iter()
            .any(|field| field.to_lowercase().contains(word))
    })
}

pub(super) fn matches_type(query: &str, kind: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        word.strip_prefix("type:").map_or_else(
            || {
                word.strip_prefix("id:")
                    .map_or_else(|| matches_query(word, fields), |id| matches_id(id, fields))
            },
            |filter| filter == kind,
        )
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
    use super::matches_type;

    #[test]
    fn filters_extension_types_and_matches_file_endings() {
        assert!(matches_type(
            "type:language .py",
            "language",
            &["Python", ".py, .pyi"]
        ));
        assert!(!matches_type(
            "type:extension python",
            "language",
            &["Python"]
        ));
        assert!(matches_type(
            "type:extension color",
            "extension",
            &["Color Picker"]
        ));
        assert!(!matches_type(
            "type:language wrong",
            "language",
            &["Python"]
        ));
    }

    #[test]
    fn id_filter_matches_only_the_exact_name_or_id() {
        assert!(matches_type(
            "type:language id:c",
            "language",
            &["C", "c", ".c, .h"]
        ));
        assert!(!matches_type(
            "type:language id:c",
            "language",
            &["CSS", "css", ".css"]
        ));
        assert!(!matches_type(
            "type:language id:c",
            "language",
            &["JavaScript", "javascript", ".js, .cjs", "c"]
        ));
        assert!(matches_type("id:rust", "language", &["Rust", "rust"]));
    }
}
