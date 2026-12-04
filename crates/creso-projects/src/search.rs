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
mod tests;
