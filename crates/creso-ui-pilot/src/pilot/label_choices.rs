//! What the pickup label picker lists: filtering the repository's labels by the typed text,
//! resolving a typed name, and the texts shown for a label. Pure, so it is tested without GPUI.

use creso_github::RepoLabel;

/// Labels whose name contains `query` (case-insensitive): names starting with it first, each
/// group in the given (name) order. An empty query keeps every label.
pub(super) fn filter_labels<'a>(labels: &'a [RepoLabel], query: &str) -> Vec<&'a RepoLabel> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return labels.iter().collect();
    }
    let (mut prefix, rest): (Vec<&RepoLabel>, Vec<&RepoLabel>) = labels
        .iter()
        .filter(|label| label.name.to_lowercase().contains(&query))
        .partition(|label| label.name.to_lowercase().starts_with(&query));
    prefix.extend(rest);
    prefix
}

/// The repository label named `name` (case-insensitive, like GitHub's label matching).
pub(super) fn find_label<'a>(labels: &'a [RepoLabel], name: &str) -> Option<&'a RepoLabel> {
    let name = name.trim();
    labels
        .iter()
        .find(|label| label.name.eq_ignore_ascii_case(name))
}

/// The label a typed name picks: an existing label in its own spelling, else the trimmed text.
/// `None` for empty input.
pub(super) fn resolve_typed(labels: &[RepoLabel], typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    Some(find_label(labels, typed).map_or_else(|| typed.to_owned(), |label| label.name.clone()))
}

/// The typed text when it names no existing label (offered as "Use …"); `None` otherwise.
pub(super) fn free_text_choice<'a>(labels: &[RepoLabel], typed: &'a str) -> Option<&'a str> {
    let typed = typed.trim();
    (!typed.is_empty() && find_label(labels, typed).is_none()).then_some(typed)
}

/// `true` when the labels are known and none is named `name` (no issue can carry it yet).
pub(super) fn is_unknown_label(labels: Option<&[RepoLabel]>, name: &str) -> bool {
    labels.is_some_and(|labels| find_label(labels, name).is_none())
}

/// `agent:ready · 12`, or just the name when the count is not known.
pub(super) fn label_with_count(name: &str, count: Option<u64>) -> String {
    count.map_or_else(|| name.to_owned(), |count| format!("{name} · {count}"))
}

#[cfg(test)]
mod tests;
