//! CresoEdit's user documentation (`docs/user/`) for the `search_docs` and `get_doc` tools.
//!
//! The Markdown files are embedded in the binary. The search index is built on the first call
//! and kept for the life of the process, so nothing runs at startup or while no agent asks.
//! Both tools are answered in the `cresoedit --mcp` bridge process (or on the socket worker
//! thread), never on the UI thread.

mod index;

#[cfg(test)]
mod tests;

use serde_json::{Value, json};

use super::model::truncate_utf8;
use super::protocol::ToolCallOutcome;
use super::{TOOL_GET_DOC, TOOL_SEARCH_DOCS};
use index::{DocIndex, Section};

/// Maximum UTF-8 bytes of Markdown returned by `get_doc`.
pub const MAX_DOC_BYTES: usize = 24 * 1024;

/// Results returned by `search_docs` when the call names no limit.
pub const DEFAULT_SEARCH_RESULTS: usize = 8;

/// Most results one `search_docs` call returns.
pub const MAX_SEARCH_RESULTS: usize = 20;

/// Longest excerpt per search result, in characters.
pub const MAX_EXCERPT_CHARS: usize = 200;

/// Longest query accepted by `search_docs`, in bytes.
const MAX_QUERY_BYTES: usize = 512;

/// One embedded documentation file: its topic id (the file name without `.md`) and text.
#[derive(Debug, Clone, Copy)]
pub struct DocTopic {
    /// Topic id agents pass to `get_doc`, for example `settings`.
    pub id: &'static str,
    /// Markdown text of the file.
    pub markdown: &'static str,
}

macro_rules! topic {
    ($id:literal) => {
        DocTopic {
            id: $id,
            markdown: include_str!(concat!("../../../../docs/user/", $id, ".md")),
        }
    };
}

/// Every user documentation topic, in reading order.
pub const TOPICS: &[DocTopic] = &[
    topic!("getting-started"),
    topic!("settings"),
    topic!("keyboard-shortcuts"),
    topic!("agents"),
    topic!("creso-pilot"),
    topic!("routines-and-tasks"),
    topic!("extensions"),
    topic!("git-and-github"),
    topic!("local-history"),
    topic!("remote-companion"),
    topic!("ssh-projects"),
    topic!("speech-input"),
    topic!("updates"),
];

/// One `search_docs` match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// Topic id of the file.
    pub topic: &'static str,
    /// Heading of the matching section (the file's title for its introduction).
    pub heading: String,
    /// Short line of the section that matches the query.
    pub excerpt: String,
}

/// Why `get_doc` could not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocError {
    /// No topic has this id.
    UnknownTopic(String),
    /// The topic has no section with this heading.
    UnknownHeading {
        /// Topic id that was asked for.
        topic: String,
        /// Heading that was asked for.
        heading: String,
    },
}

impl std::fmt::Display for DocError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownTopic(topic) => write!(
                f,
                "Unknown topic `{topic}`. Topics: {}.",
                topic_ids().join(", ")
            ),
            Self::UnknownHeading { topic, heading } => {
                let headings = DocIndex::get()
                    .sections_of(topic)
                    .map(|section| section.heading.as_str())
                    .collect::<Vec<_>>();
                write!(
                    f,
                    "Topic `{topic}` has no heading `{heading}`. Headings: {}.",
                    headings.join(" | ")
                )
            }
        }
    }
}

/// Ids of every topic, in reading order.
#[must_use]
pub fn topic_ids() -> Vec<&'static str> {
    TOPICS.iter().map(|topic| topic.id).collect()
}

/// Sections that match `query`, best first, at most `limit`.
#[must_use]
pub fn search(query: &str, limit: usize) -> Vec<SearchHit> {
    let index = DocIndex::get();
    index
        .rank(query)
        .into_iter()
        .take(limit)
        .filter_map(|position| index.section(position))
        .map(|section| SearchHit {
            topic: section.topic,
            heading: section.heading.clone(),
            excerpt: section.excerpt(query, MAX_EXCERPT_CHARS),
        })
        .collect()
}

/// Markdown of `topic`, or of its section `heading` (matched without case) including its
/// subsections.
///
/// # Errors
///
/// Returns [`DocError`] for an unknown topic or heading.
pub fn lookup(topic: &str, heading: Option<&str>) -> Result<&'static str, DocError> {
    let topic = topic.trim();
    let Some(doc) = TOPICS.iter().find(|doc| doc.id.eq_ignore_ascii_case(topic)) else {
        return Err(DocError::UnknownTopic(topic.to_owned()));
    };
    let text = match heading.map(str::trim).filter(|heading| !heading.is_empty()) {
        None => doc.markdown,
        Some(heading) => DocIndex::get()
            .find_heading(doc.id, heading)
            .map(Section::markdown)
            .ok_or_else(|| DocError::UnknownHeading {
                topic: doc.id.to_owned(),
                heading: heading.to_owned(),
            })?,
    };
    Ok(text)
}

/// `markdown` cut to `max_bytes`, with a note when it was cut.
#[must_use]
pub fn capped_doc(markdown: &str, max_bytes: usize) -> String {
    match truncate_utf8(markdown, max_bytes) {
        (text, false) => text.to_owned(),
        (text, true) => format!(
            "{text}\n\n[Truncated at {max_bytes} bytes. Ask get_doc for one heading of this topic.]"
        ),
    }
}

/// Answers `search_docs` and `get_doc`; `None` for every other tool.
#[must_use]
pub fn call_tool(tool: &str, arguments: &Value) -> Option<ToolCallOutcome> {
    match tool {
        TOOL_SEARCH_DOCS => Some(call_search(arguments)),
        TOOL_GET_DOC => Some(call_get_doc(arguments)),
        _ => None,
    }
}

fn call_search(arguments: &Value) -> ToolCallOutcome {
    let query = arguments
        .get("query")
        .and_then(Value::as_str)
        .map_or("", str::trim);
    if query.is_empty() {
        return ToolCallOutcome::Err(String::from("`query` must be a non-empty string."));
    }
    let (query, _) = truncate_utf8(query, MAX_QUERY_BYTES);
    let limit = arguments
        .get("limit")
        .and_then(Value::as_u64)
        .and_then(|limit| usize::try_from(limit).ok())
        .unwrap_or(DEFAULT_SEARCH_RESULTS)
        .clamp(1, MAX_SEARCH_RESULTS);
    let hits = search(query, limit);
    let results: Vec<Value> = hits
        .iter()
        .map(|hit| {
            json!({
                "topic": hit.topic,
                "heading": hit.heading,
                "excerpt": hit.excerpt,
            })
        })
        .collect();
    let payload = if hits.is_empty() {
        json!({
            "query": query,
            "results": results,
            "topics": topic_ids(),
            "hint": "No section matched. Try other words or open a topic with get_doc.",
        })
    } else {
        json!({ "query": query, "results": results })
    };
    encode(&payload)
}

fn call_get_doc(arguments: &Value) -> ToolCallOutcome {
    let Some(topic) = arguments.get("topic").and_then(Value::as_str) else {
        return ToolCallOutcome::Err(format!(
            "`topic` is required. Topics: {}.",
            topic_ids().join(", ")
        ));
    };
    let heading = arguments.get("heading").and_then(Value::as_str);
    match lookup(topic, heading) {
        Ok(text) => ToolCallOutcome::Ok(capped_doc(text, MAX_DOC_BYTES)),
        Err(error) => ToolCallOutcome::Err(error.to_string()),
    }
}

fn encode(payload: &Value) -> ToolCallOutcome {
    serde_json::to_string_pretty(payload).map_or_else(
        |error| ToolCallOutcome::Err(format!("Could not encode the result: {error}")),
        ToolCallOutcome::Ok,
    )
}
