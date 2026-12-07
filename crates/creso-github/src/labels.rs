//! Repository labels with their number of open issues (Creso Pilot's pickup label picker).
//!
//! `gh label list` cannot report issue counts, so one GraphQL query through `gh api` returns
//! names and open-issue counts together (one call per 100 labels).

use serde::Deserialize;

use crate::{GhCli, GhError};

/// Labels per GraphQL page (the API maximum).
const PAGE_SIZE: &str = "100";
/// Upper bound on pages, so a broken cursor can never loop forever (10 000 labels).
const MAX_PAGES: usize = 100;

const LABELS_QUERY: &str = "query($owner: String!, $name: String!, $first: Int!, $after: String) {
  repository(owner: $owner, name: $name) {
    labels(first: $first, after: $after, orderBy: {field: NAME, direction: ASC}) {
      nodes { name issues(states: OPEN) { totalCount } }
      pageInfo { hasNextPage endCursor }
    }
  }
}";

/// A repository label and how many open issues carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoLabel {
    /// Label name.
    pub name: String,
    /// Number of open issues with the label.
    pub open_issues: u64,
}

/// One page of labels and the cursor of the next page, if there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelPage {
    /// Labels on this page.
    pub labels: Vec<RepoLabel>,
    /// Cursor for the next page (`None` on the last page).
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawResponse {
    data: Option<RawData>,
}

#[derive(Debug, Deserialize)]
struct RawData {
    repository: Option<RawRepository>,
}

#[derive(Debug, Deserialize)]
struct RawRepository {
    labels: Option<RawLabels>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLabels {
    #[serde(default)]
    nodes: Vec<Option<RawLabelNode>>,
    page_info: Option<RawPageInfo>,
}

#[derive(Debug, Deserialize)]
struct RawLabelNode {
    #[serde(default)]
    name: String,
    issues: Option<RawCount>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCount {
    #[serde(default)]
    total_count: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPageInfo {
    #[serde(default)]
    has_next_page: bool,
    end_cursor: Option<String>,
}

/// Parses one page of the labels GraphQL query. A missing repository or label list reads as an
/// empty last page; labels without a name are skipped.
///
/// # Errors
///
/// Returns a JSON error when the output is not a GraphQL response object.
pub fn parse_label_page(json: &str) -> Result<LabelPage, serde_json::Error> {
    let raw: RawResponse = serde_json::from_str(json)?;
    let Some(labels) = raw
        .data
        .and_then(|data| data.repository)
        .and_then(|repo| repo.labels)
    else {
        return Ok(LabelPage {
            labels: Vec::new(),
            next_cursor: None,
        });
    };
    let next_cursor = labels
        .page_info
        .filter(|info| info.has_next_page)
        .and_then(|info| info.end_cursor)
        .filter(|cursor| !cursor.is_empty());
    let labels = labels
        .nodes
        .into_iter()
        .flatten()
        .filter(|node| !node.name.trim().is_empty())
        .map(|node| RepoLabel {
            name: node.name,
            open_issues: node.issues.map_or(0, |count| count.total_count),
        })
        .collect();
    Ok(LabelPage {
        labels,
        next_cursor,
    })
}

impl GhCli {
    /// All labels of the repository with their open-issue counts, sorted by name.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn repo_labels(&self) -> Result<Vec<RepoLabel>, GhError> {
        let query = format!("query={LABELS_QUERY}");
        let first = format!("first={PAGE_SIZE}");
        let mut labels = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let after = cursor.as_ref().map(|c| format!("after={c}"));
            let mut args = vec![
                "api",
                "graphql",
                "-F",
                "owner={owner}",
                "-F",
                "name={repo}",
                "-F",
                first.as_str(),
                "-f",
                query.as_str(),
            ];
            if let Some(after) = after.as_deref() {
                args.extend(["-f", after]);
            }
            let page = parse_label_page(&self.run(&args)?)?;
            labels.extend(page.labels);
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(labels)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{LabelPage, RepoLabel, parse_label_page};

    #[test]
    fn parses_labels_with_open_issue_counts() -> Result<(), Box<dyn Error>> {
        let json = r#"{"data":{"repository":{"labels":{"nodes":[
            {"name":"agent:ready","issues":{"totalCount":12}},
            {"name":"bug","issues":{"totalCount":0}},
            {"name":"","issues":{"totalCount":3}},
            null,
            {"name":"docs"}
        ],"pageInfo":{"hasNextPage":false,"endCursor":"MTg"}}}}}"#;
        let page = parse_label_page(json)?;
        assert_eq!(
            page.labels,
            [
                RepoLabel {
                    name: String::from("agent:ready"),
                    open_issues: 12
                },
                RepoLabel {
                    name: String::from("bug"),
                    open_issues: 0
                },
                RepoLabel {
                    name: String::from("docs"),
                    open_issues: 0
                },
            ]
        );
        assert_eq!(page.next_cursor, None);
        Ok(())
    }

    #[test]
    fn next_cursor_only_when_more_pages_follow() -> Result<(), Box<dyn Error>> {
        let more = r#"{"data":{"repository":{"labels":{"nodes":[],
            "pageInfo":{"hasNextPage":true,"endCursor":"abc"}}}}}"#;
        assert_eq!(parse_label_page(more)?.next_cursor.as_deref(), Some("abc"));
        let empty_cursor = r#"{"data":{"repository":{"labels":{"nodes":[],
            "pageInfo":{"hasNextPage":true,"endCursor":""}}}}}"#;
        assert_eq!(parse_label_page(empty_cursor)?.next_cursor, None);
        Ok(())
    }

    #[test]
    fn missing_repository_is_an_empty_page() -> Result<(), Box<dyn Error>> {
        let empty = LabelPage {
            labels: Vec::new(),
            next_cursor: None,
        };
        assert_eq!(parse_label_page(r#"{"data":{"repository":null}}"#)?, empty);
        assert_eq!(parse_label_page(r#"{"errors":[{"message":"x"}]}"#)?, empty);
        assert!(parse_label_page("[]").is_err());
        Ok(())
    }
}
