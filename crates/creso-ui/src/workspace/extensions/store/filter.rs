//! Extensions search: words match name, ID, or description; `type:` filters by kind.

pub(in crate::workspace::extensions) fn matches_query(query: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        fields
            .iter()
            .any(|field| field.to_lowercase().contains(word))
    })
}

pub(super) fn matches_type(query: &str, kind: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        word.strip_prefix("type:")
            .map_or_else(|| matches_query(word, fields), |filter| filter == kind)
    })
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
}
