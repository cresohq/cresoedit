//! Project search on an SSH host: `rg` (or `grep`) on the host finds candidate lines, and the
//! same [`SearchPattern`](crate::content_search::SearchPattern) as for local projects picks the
//! matches and their columns.

use std::path::Path;

use creso_ssh::search::SearchQuery;
use tracing::debug;

use super::{
    SearchRun, TextSearchHit, TextSearchResult, make_preview_from_bytes, utf8_column, utf8_len,
};

/// Searches the remote project of `run`, handing hits to `on_batch` in one batch.
pub(super) fn search_text(
    run: &SearchRun<'_>,
    on_batch: impl Fn(&[TextSearchHit]) -> bool,
) -> TextSearchResult {
    if run.pattern.is_empty() || run.max_results == 0 {
        return TextSearchResult::default();
    }
    let (pattern, regex) = run.pattern.remote_prefilter();
    let query = SearchQuery {
        pattern,
        regex,
        case_sensitive: false,
        whole_word: false,
        respect_gitignore: run.respect_gitignore,
        // Candidate lines may fail the exact pattern or the path filters; read a margin.
        max_lines: run.max_results.saturating_mul(4).saturating_add(64),
    };
    let candidates = match creso_ssh::ops::search(run.root, &query) {
        Ok(candidates) => candidates,
        Err(err) => {
            debug!(root = %run.root.display(), %err, "Remote project search failed");
            return TextSearchResult {
                error: Some(format!("Search on the SSH host failed: {err}")),
                ..TextSearchResult::default()
            };
        }
    };
    let mut result = TextSearchResult {
        // The host stopped at the line limit: more matches may follow.
        truncated: candidates.len() >= query.max_lines,
        ..TextSearchResult::default()
    };
    for (full_path, candidate) in candidates {
        let relative = Path::new(&candidate.path);
        if !passes_filters(run, relative) {
            continue;
        }
        let line = candidate.text.as_bytes();
        let Some(found) = run.pattern.find_in_line(line, 0) else {
            continue;
        };
        if result.hits.len() >= run.max_results {
            result.truncated = true;
            break;
        }
        result.hits.push(TextSearchHit {
            full_path,
            relative_path: candidate.path.clone(),
            line_number: candidate.line,
            column: utf8_column(line, found.start),
            match_chars: utf8_len(line.get(found).unwrap_or_default()),
            line_preview: make_preview_from_bytes(line),
        });
    }
    if !result.hits.is_empty() && !on_batch(&result.hits) {
        return TextSearchResult::default();
    }
    result
}

/// Applies the include and exclude globs of the search panel to a relative path.
fn passes_filters(run: &SearchRun<'_>, relative: &Path) -> bool {
    let included = run.include.is_empty()
        || relative
            .ancestors()
            .any(|path| !path.as_os_str().is_empty() && run.include.is_match(path));
    let excluded = !run.exclude.is_empty()
        && relative
            .ancestors()
            .any(|path| !path.as_os_str().is_empty() && run.exclude.is_match(path));
    included && !excluded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_search::{SearchOptions, SearchPattern};
    use globset::GlobSet;

    #[test]
    fn a_disconnected_host_reports_an_error_instead_of_searching_locally() {
        let root = creso_ssh::encode("never-connected.invalid", "/srv/app");
        let include = GlobSet::empty();
        let run = SearchRun {
            root: &root,
            pattern: SearchPattern::literal("fn", false),
            max_results: 10,
            include: &include,
            exclude: GlobSet::empty(),
            respect_gitignore: true,
        };
        let result = search_text(&run, |_| true);
        assert_eq!(result.hits.len(), 0);
        assert!(
            result
                .error
                .as_deref()
                .is_some_and(|err| err.contains("not connected")),
            "{result:?}"
        );
    }

    #[test]
    fn regex_prefilters_keep_the_expression() -> Result<(), crate::SearchPatternError> {
        let options = SearchOptions {
            case_sensitive: true,
            regex: true,
            whole_word: true,
        };
        let pattern = SearchPattern::new("fn\\s+main", options)?;
        assert_eq!(pattern.remote_prefilter(), ("fn\\s+main".to_owned(), true));
        let literal = SearchPattern::literal("Needle", true);
        assert_eq!(literal.remote_prefilter(), ("Needle".to_owned(), false));
        Ok(())
    }
}
