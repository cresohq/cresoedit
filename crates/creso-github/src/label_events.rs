//! Which event put a label on an issue (Creso Pilot: whose `agent:working` is it?).

use serde::Deserialize;

use crate::{GhCli, GhError};

/// The newest label events are enough: only the last one of the label counts.
const LABEL_EVENTS_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    issue(number: $number) {
      timelineItems(last: 100, itemTypes: [LABELED_EVENT, UNLABELED_EVENT]) {
        nodes {
          __typename
          ... on LabeledEvent { id label { name } }
          ... on UnlabeledEvent { id label { name } }
        }
      }
    }
  }
}";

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
    issue: Option<RawIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIssue {
    timeline_items: RawItems,
}

#[derive(Debug, Deserialize)]
struct RawItems {
    #[serde(default)]
    nodes: Vec<Option<RawEvent>>,
}

#[derive(Debug, Deserialize)]
struct RawEvent {
    #[serde(rename = "__typename", default)]
    kind: String,
    #[serde(default)]
    id: String,
    label: Option<RawLabel>,
}

#[derive(Debug, Deserialize)]
struct RawLabel {
    #[serde(default)]
    name: String,
}

/// Reads the id of the event that put `label` on the issue, from the label events query.
///
/// `None` when the newest event of the label removed it, or when there is none.
///
/// # Errors
///
/// Returns a JSON error when the output is not a GraphQL response object.
pub fn parse_labeling(json: &str, label: &str) -> Result<Option<String>, serde_json::Error> {
    let raw: RawResponse = serde_json::from_str(json)?;
    let events = raw
        .data
        .and_then(|data| data.repository)
        .and_then(|repo| repo.issue)
        .map_or_else(Vec::new, |issue| issue.timeline_items.nodes);
    Ok(events
        .into_iter()
        .flatten()
        .rfind(|event| {
            event
                .label
                .as_ref()
                .is_some_and(|found| found.name.eq_ignore_ascii_case(label))
        })
        .filter(|event| event.kind == "LabeledEvent" && !event.id.is_empty())
        .map(|event| event.id))
}

impl GhCli {
    /// Id of the event that put `label` on the issue. It changes whenever the label is removed
    /// and set again, by anyone. `None` when the issue does not carry the label.
    ///
    /// `url` is the issue's link: `gh api` asks the default host otherwise, which is another one
    /// when the user is also signed in to a GitHub Enterprise server.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn labeling(&self, number: u64, url: &str, label: &str) -> Result<Option<String>, GhError> {
        let number = format!("number={number}");
        let query = format!("query={LABEL_EVENTS_QUERY}");
        let mut args = vec![
            "api",
            "graphql",
            "-F",
            "owner={owner}",
            "-F",
            "name={repo}",
            "-F",
            number.as_str(),
            "-f",
            query.as_str(),
        ];
        if let Some(host) = host_of(url) {
            args.extend(["--hostname", host]);
        }
        Ok(parse_labeling(&self.run(&args)?, label)?)
    }
}

/// The host of a web link.
fn host_of(url: &str) -> Option<&str> {
    url.strip_prefix("https://")?
        .split('/')
        .next()
        .filter(|host| !host.is_empty())
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{host_of, parse_labeling};

    fn response(events: &str) -> String {
        format!(
            r#"{{"data":{{"repository":{{"issue":{{"timelineItems":{{"nodes":[{events}]}}}}}}}}}}"#
        )
    }

    #[test]
    fn the_newest_labeling_counts() -> Result<(), Box<dyn Error>> {
        let events = r#"
            {"__typename":"LabeledEvent","id":"LE_1","label":{"name":"agent:working"}},
            {"__typename":"UnlabeledEvent","id":"UE_1","label":{"name":"agent:working"}},
            {"__typename":"LabeledEvent","id":"LE_2","label":{"name":"Agent:Working"}},
            {"__typename":"UnlabeledEvent","id":"UE_2","label":{"name":"agent:ready"}},
            null"#;
        let found = parse_labeling(&response(events), "agent:working")?;
        assert_eq!(found.as_deref(), Some("LE_2"));
        Ok(())
    }

    #[test]
    fn a_removed_or_missing_label_has_no_labeling() -> Result<(), Box<dyn Error>> {
        let events = r#"
            {"__typename":"LabeledEvent","id":"LE_1","label":{"name":"agent:working"}},
            {"__typename":"UnlabeledEvent","id":"UE_1","label":{"name":"agent:working"}}"#;
        assert_eq!(parse_labeling(&response(events), "agent:working")?, None);
        assert_eq!(parse_labeling(&response(""), "agent:working")?, None);
        let gone = r#"{"data":{"repository":{"issue":null}}}"#;
        assert_eq!(parse_labeling(gone, "agent:working")?, None);
        Ok(())
    }

    #[test]
    fn the_host_comes_from_the_issue_link() {
        let host = host_of("https://ghe.example.com/o/r/issues/7");
        assert_eq!(host, Some("ghe.example.com"));
        assert_eq!(host_of(""), None);
        assert_eq!(host_of("https:///o/r"), None);
    }
}
