//! Small text helpers shared by several crates.

/// `text` without `prefix`, ignoring ASCII case, like [`str::strip_prefix`].
pub fn strip_prefix_ignore_ascii_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, rest) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

/// The name of the file or folder at `path` for display, or the whole path when it has none.
#[must_use]
pub fn file_label(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{file_label, strip_prefix_ignore_ascii_case};

    #[test]
    fn labels_a_path_with_its_last_part() {
        assert_eq!(file_label(Path::new("/home/ada/clone")), "clone");
        assert_eq!(file_label(Path::new("/")), "/");
    }

    #[test]
    fn strips_a_prefix_in_any_case() {
        assert_eq!(strip_prefix_ignore_ascii_case("UTC+2", "utc"), Some("+2"));
        assert_eq!(strip_prefix_ignore_ascii_case("utc", "UTC"), Some(""));
        assert_eq!(strip_prefix_ignore_ascii_case("GMT", "utc"), None);
        assert_eq!(strip_prefix_ignore_ascii_case("u", "utc"), None);
        // The prefix would end inside a character.
        assert_eq!(strip_prefix_ignore_ascii_case("aä", "ab"), None);
    }
}
