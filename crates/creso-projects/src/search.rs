//! Ultra-fast fuzzy file search for Quick Open (`Cmd+P`) powered by `nucleo-matcher`.

use std::path::PathBuf;

use creso_core::LanguageId;
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::ProjectFile;

/// A single ranked match returned by [`fuzzy_search_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickOpenMatch {
    /// Absolute path of the matched file.
    pub full_path: PathBuf,
    /// Relative path displayed in the Quick Open list.
    pub relative_path: String,
    /// Detected language of the file.
    pub language: LanguageId,
    /// Match relevance score (higher is better).
    pub score: u32,
}

/// Ranks project files matching `query` using path-aware fuzzy matching.
pub fn fuzzy_search_files(files: &[ProjectFile], query: &str, limit: usize) -> Vec<QuickOpenMatch> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return files
            .iter()
            .take(limit)
            .map(|file| QuickOpenMatch {
                full_path: file.full_path.clone(),
                relative_path: file.relative_path.clone(),
                language: file.language,
                score: 0,
            })
            .collect();
    }

    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    // Always ignore case: `CaseMatching::Smart` flips to case-sensitive as soon as
    // the query contains any uppercase letter, which makes Quick Open drop matches
    // when the user capitalizes a character that does not match the on-disk path.
    let pattern = Pattern::new(
        trimmed,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );

    let mut scratch = Vec::new();
    let mut ranked: Vec<QuickOpenMatch> = files
        .iter()
        .filter_map(|file| {
            scratch.clear();
            let haystack = Utf32Str::new(&file.relative_path, &mut scratch);
            pattern
                .score(haystack, &mut matcher)
                .map(|score| QuickOpenMatch {
                    full_path: file.full_path.clone(),
                    relative_path: file.relative_path.clone(),
                    language: file.language,
                    score,
                })
        })
        .collect();

    ranked.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.relative_path.len().cmp(&right.relative_path.len()))
            .then_with(|| left.relative_path.cmp(&right.relative_path))
    });
    ranked.truncate(limit);
    ranked
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;
    use std::path::PathBuf;

    use super::{QuickOpenMatch, fuzzy_search_files};
    use crate::ProjectFile;
    use creso_core::LanguageId;
    use proptest::prelude::*;

    fn sample_files() -> Vec<ProjectFile> {
        [
            ("Cargo.toml", LanguageId::Toml),
            ("crates/creso-core/src/document.rs", LanguageId::Rust),
            ("crates/creso-ui/src/workspace.rs", LanguageId::Rust),
            ("public/index.php", LanguageId::Php),
        ]
        .into_iter()
        .map(|(rel, language)| ProjectFile {
            full_path: PathBuf::from("/repo").join(rel),
            relative_path: rel.to_owned(),
            language,
        })
        .collect()
    }

    #[test]
    fn empty_query_returns_capped_list() {
        let files = sample_files();
        let results = fuzzy_search_files(&files, "", 2);
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn fuzzy_query_ranks_best_path_first() {
        let files = sample_files();
        let results = fuzzy_search_files(&files, "ws.rs", 10);
        let first = results.first();
        assert!(first.is_some());
        assert_eq!(
            first.map(|m| m.relative_path.as_str()),
            Some("crates/creso-ui/src/workspace.rs")
        );
    }

    #[test]
    fn php_file_matches_cleanly() {
        let files = sample_files();
        let results = fuzzy_search_files(&files, "idxphp", 5);
        assert_eq!(
            results.first().map(|m| m.relative_path.as_str()),
            Some("public/index.php")
        );
    }

    #[test]
    fn uppercase_query_still_matches_lowercase_path() {
        let files = vec![ProjectFile {
            full_path: PathBuf::from("/repo/README.md"),
            relative_path: "README.md".to_owned(),
            language: LanguageId::Markdown,
        }];

        let lower = fuzzy_search_files(&files, "readme.md", 5);
        let mixed = fuzzy_search_files(&files, "Readme.md", 5);
        let upper = fuzzy_search_files(&files, "README.md", 5);

        assert_eq!(
            lower.first().map(|m| m.relative_path.as_str()),
            Some("README.md")
        );
        assert_eq!(
            mixed.first().map(|m| m.relative_path.as_str()),
            Some("README.md")
        );
        assert_eq!(
            upper.first().map(|m| m.relative_path.as_str()),
            Some("README.md")
        );
    }

    fn sort_cmp(left: &QuickOpenMatch, right: &QuickOpenMatch) -> Ordering {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.relative_path.len().cmp(&right.relative_path.len()))
            .then_with(|| left.relative_path.cmp(&right.relative_path))
    }

    fn arb_files() -> impl Strategy<Value = Vec<ProjectFile>> {
        let segment = prop::collection::vec(proptest::char::range('a', 'z'), 1..9)
            .prop_map(|chars| chars.into_iter().collect::<String>());
        let extension = prop::option::of(
            prop::collection::vec(proptest::char::range('a', 'z'), 1..5)
                .prop_map(|chars| chars.into_iter().collect::<String>()),
        );
        let relative_path = (prop::collection::vec(segment.clone(), 1..5), extension).prop_map(
            |(segments, extension)| {
                let mut path = segments.join("/");
                if let Some(ext) = extension {
                    path.push('.');
                    path.push_str(&ext);
                }
                path
            },
        );

        prop::collection::vec(relative_path, 0..40).prop_map(|paths| {
            paths
                .into_iter()
                .map(|relative_path| ProjectFile {
                    full_path: PathBuf::from("/repo").join(&relative_path),
                    relative_path,
                    language: LanguageId::Rust,
                })
                .collect()
        })
    }

    proptest! {
        #[test]
        fn empty_query_keeps_prefix_and_zero_scores(files in arb_files(), limit in 0usize..50) {
            let results = fuzzy_search_files(&files, "   ", limit);
            let expected_len = usize::min(limit, files.len());
            prop_assert_eq!(results.len(), expected_len);

            for (result, source) in results.iter().zip(files.iter().take(limit)) {
                prop_assert_eq!(&result.relative_path, &source.relative_path);
                prop_assert_eq!(&result.full_path, &source.full_path);
                prop_assert_eq!(result.score, 0);
            }
        }

        #[test]
        fn non_empty_query_results_are_sorted_and_capped(
            files in arb_files(),
            query in prop::collection::vec(
                prop_oneof![
                    Just(' '),
                    Just('/'),
                    Just('.'),
                    Just('_'),
                    proptest::char::range('a', 'z'),
                    proptest::char::range('0', '9')
                ],
                1..13
            ).prop_map(|chars| chars.into_iter().collect::<String>()),
            limit in 0usize..50,
        ) {
            prop_assume!(!query.trim().is_empty());
            let results = fuzzy_search_files(&files, &query, limit);
            prop_assert!(results.len() <= limit);

            for pair in results.windows(2) {
                let [left, right] = pair else { continue };
                prop_assert_ne!(sort_cmp(left, right), Ordering::Greater);
            }

            for result in &results {
                prop_assert!(files.iter().any(|file|
                    file.relative_path == result.relative_path
                        && file.full_path == result.full_path
                        && file.language == result.language
                ));
            }
        }
    }
}
