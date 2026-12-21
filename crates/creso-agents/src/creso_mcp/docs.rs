//! CresoEdit's user documentation (`docs/user/`) and extension developer guide
//! (`docs/extension-api.md`, the developer part of `extensions/README.md`) for the `search_docs`
//! and `get_doc` tools.
//!
//! The Markdown files are embedded in the binary; relative repository links are turned into
//! GitHub links while the index is built. The search index is built on the first call
//! and kept for the life of the process, so nothing runs at startup or while no agent asks.
//! Both tools are answered in the `cresoedit --mcp` bridge process (or on the socket worker
//! thread), never on the UI thread.

mod index;
mod sources;

#[cfg(test)]
mod tests;

use serde_json::{Value, json};

use super::model::truncate_utf8;
use super::protocol::ToolCallOutcome;
use super::{TOOL_GET_DOC, TOOL_SEARCH_DOCS};
use index::{DocIndex, Section};
pub use sources::{DocSource, Excerpt, GIT_REF, REPOSITORY_URL, SOURCES};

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

/// One documentation topic as agents read it: its id and prepared Markdown text.
#[derive(Debug, Clone, Copy)]
pub struct DocTopic {
    /// Topic id agents pass to `get_doc`, for example `settings`.
    pub id: &'static str,
    /// Markdown text of the topic.
    pub markdown: &'static str,
}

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
    SOURCES.iter().map(|source| source.id).collect()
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

/// Markdown of `topic`, or of its section `heading` including its subsections. The heading is
/// matched without case or as its GitHub anchor (`text-buffer-editors`, `#panels`).
///
/// # Errors
///
/// Returns [`DocError`] for an unknown topic or heading.
pub fn lookup(topic: &str, heading: Option<&str>) -> Result<&'static str, DocError> {
    let topic = topic.trim();
    let index = DocIndex::get();
    let Some(doc) = index.topic(topic) else {
        return Err(DocError::UnknownTopic(topic.to_owned()));
    };
    let text = match heading.map(str::trim).filter(|heading| !heading.is_empty()) {
        None => doc.markdown,
        Some(heading) => index
            .find_heading(doc.id, heading)
            .map(Section::markdown)
            .ok_or_else(|| DocError::UnknownHeading {
                topic: doc.id.to_owned(),
                heading: heading.to_owned(),
            })?,
    };
    Ok(text)
}

/// `markdown` cut to `max_bytes`, with a note when it was cut that names the `headings` to ask
/// for instead.
#[must_use]
pub fn capped_doc(markdown: &str, max_bytes: usize, headings: &[&str]) -> String {
    match truncate_utf8(markdown, max_bytes) {
        (text, false) => text.to_owned(),
        (text, true) if headings.is_empty() => format!(
            "{text}\n\n[Truncated at {max_bytes} bytes. Ask get_doc for one heading of this topic.]"
        ),
        (text, true) => format!(
            "{text}\n\n[Truncated at {max_bytes} bytes. Read the rest one section at a time: call \
             get_doc again with this topic and `heading` set to one of: {}.]",
            headings.join(" | ")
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
        Ok(text) => {
            let index = DocIndex::get();
            let id = index.topic(topic).map_or("", |doc| doc.id);
            let headings: Vec<&str> = index
                .sections_of(id)
                .skip(1)
                .map(|section| section.heading.as_str())
                .collect();
            ToolCallOutcome::Ok(capped_doc(text, MAX_DOC_BYTES, &headings))
        }
        Err(error) => ToolCallOutcome::Err(error.to_string()),
    }
}

fn encode(payload: &Value) -> ToolCallOutcome {
    serde_json::to_string_pretty(payload).map_or_else(
        |error| ToolCallOutcome::Err(format!("Could not encode the result: {error}")),
        ToolCallOutcome::Ok,
    )
}
