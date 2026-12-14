//! Go to Definition, Find References and Rename Symbol on the language-tool session of an open
//! document. Every request carries the document's handle and revision; the caller sends the
//! waiting edits first, through the same queue.

use std::ops::Range;
use std::time::Duration;

use creso_core::Rope;
use creso_extension_api::language::navigation::{
    DEFINITION_BUDGET_MS, MAX_LOCATIONS, valid_new_name,
};
use creso_extension_api::language::{
    self, Location, Locations, PositionParams, RenameParams, WorkspaceEdit, method,
};

use super::LanguageTools;
use crate::ExtensionError;
use crate::session::CallOptions;

/// How long Go to Definition waits before it falls back to the symbol index.
pub const DEFINITION_BUDGET: Duration = Duration::from_millis(DEFINITION_BUDGET_MS);
/// How long Find References waits; the user watches a progress message.
const REFERENCES_DEADLINE: Duration = Duration::from_secs(20);
/// How long Rename Symbol waits.
const RENAME_DEADLINE: Duration = Duration::from_secs(20);

/// Which navigation request to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    /// Go to Definition.
    Definition,
    /// Find References.
    References,
}

impl Navigation {
    const fn capability(self) -> &'static str {
        match self {
            Self::Definition => language::DEFINITION_CAPABILITY,
            Self::References => language::REFERENCES_CAPABILITY,
        }
    }

    const fn method(self) -> &'static str {
        match self {
            Self::Definition => method::DEFINITION,
            Self::References => method::REFERENCES,
        }
    }

    const fn deadline(self) -> Duration {
        match self {
            Self::Definition => DEFINITION_BUDGET,
            Self::References => REFERENCES_DEADLINE,
        }
    }
}

/// A navigation request about an open document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionRequest {
    /// Host id of the document.
    pub document: u64,
    /// The document's revision.
    pub revision: u64,
    /// Byte offset of the cursor or click.
    pub offset: usize,
}

impl LanguageTools {
    /// Whether the tool following `document` offers `feature` and the session negotiated it.
    /// Cheap; `false` before the session started.
    pub fn offers(&self, document: u64, feature: Navigation) -> bool {
        self.offers_capability(document, feature.capability())
    }

    /// Whether the tool following `document` offers Rename Symbol. Cheap.
    pub fn offers_rename(&self, document: u64) -> bool {
        self.offers_capability(document, language::RENAME_CAPABILITY)
    }

    fn offers_capability(&self, document: u64, capability: &str) -> bool {
        let state = self.state();
        let Some(open) = state.documents.get(&document) else {
            return false;
        };
        let declared = self
            .tools
            .iter()
            .find(|tool| tool.id == open.tool)
            .is_some_and(|tool| match capability {
                language::DEFINITION_CAPABILITY => tool.definition,
                language::REFERENCES_CAPABILITY => tool.references,
                language::RENAME_CAPABILITY => tool.rename,
                _ => false,
            });
        declared
            && state
                .session
                .as_ref()
                .is_some_and(|session| session.supports(capability))
    }

    /// Asks for definitions or references at `request.offset` while `keep_waiting` holds.
    /// `text` is the document at the request's revision. `None` when the extension has no
    /// answer. Blocks for at most the feature's deadline.
    ///
    /// # Errors
    /// Fails when the document is not open, the tool does not offer the feature, on timeouts,
    /// cancellation, error answers and invalid answers.
    pub fn locate(
        &self,
        feature: Navigation,
        request: &PositionRequest,
        text: &Rope,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Option<Locations>, ExtensionError> {
        if !self.offers(request.document, feature) {
            return Err(ExtensionError::Provider(
                "The extension does not offer this command".into(),
            ));
        }
        let (session, handle, _) = self.document(request.document)?;
        let params = PositionParams {
            tool: self.document_tool(request.document)?,
            path: self.document_path(request.document)?,
            offset: request.offset,
        };
        let options = CallOptions {
            deadline: feature.deadline(),
            handle: Some(handle),
            revision: Some(request.revision),
        };
        let params = serde_json::to_value(&params).map_err(ExtensionError::Request)?;
        let value = session
            .call(feature.method(), params, options)?
            .wait_while(keep_waiting)?;
        let answer: Option<Locations> = self.parse(value)?;
        check_locations(answer, text).map_err(|reason| {
            tracing::debug!(extension = %self.key.extension_id, %reason, "rejected locations");
            ExtensionError::InvalidResponse
        })
    }

    /// Asks the extension to rename the symbol at `request.offset` to `new_name`. `None` when
    /// there is nothing to rename. The edits are checked for limits and order; their ranges
    /// are checked against each file's text when they are applied. Blocks.
    ///
    /// # Errors
    /// Fails for an invalid name, when the tool does not rename, on timeouts, error answers
    /// (with the extension's message) and invalid answers.
    pub fn rename(
        &self,
        request: &PositionRequest,
        new_name: &str,
    ) -> Result<Option<WorkspaceEdit>, ExtensionError> {
        if !valid_new_name(new_name) {
            return Err(ExtensionError::Provider(
                "Enter a name on one line, at most 256 bytes".into(),
            ));
        }
        if !self.offers_rename(request.document) {
            return Err(ExtensionError::Provider(
                "The extension does not rename symbols".into(),
            ));
        }
        let (session, handle, _) = self.document(request.document)?;
        let params = RenameParams {
            tool: self.document_tool(request.document)?,
            path: self.document_path(request.document)?,
            offset: request.offset,
            new_name: new_name.to_owned(),
        };
        let options = CallOptions {
            deadline: RENAME_DEADLINE,
            handle: Some(handle),
            revision: Some(request.revision),
        };
        let answer: Option<WorkspaceEdit> =
            self.call(&session, method::RENAME, &params, options)?;
        if let Some(Err(reason)) = answer.as_ref().map(WorkspaceEdit::validate) {
            tracing::debug!(extension = %self.key.extension_id, %reason, "rejected rename");
            return Err(ExtensionError::Provider(format!(
                "The extension returned an invalid rename: {reason}"
            )));
        }
        Ok(answer)
    }

    fn document_tool(&self, document: u64) -> Result<String, ExtensionError> {
        self.state()
            .documents
            .get(&document)
            .map(|open| open.tool.clone())
            .ok_or_else(|| ExtensionError::Provider("The document is not open".into()))
    }

    fn document_path(&self, document: u64) -> Result<String, ExtensionError> {
        self.state()
            .documents
            .get(&document)
            .map(|open| open.path.clone())
            .ok_or_else(|| ExtensionError::Provider("The document is not open".into()))
    }
}

/// Checks an answer against the request's text: limits, and the origin on character
/// boundaries. `None` for no answer or no locations.
///
/// # Errors
/// Names the broken rule.
pub fn check_locations(
    answer: Option<Locations>,
    text: &Rope,
) -> Result<Option<Locations>, &'static str> {
    let Some(answer) = answer else {
        return Ok(None);
    };
    answer.validate(text.len())?;
    if answer
        .origin
        .as_ref()
        .is_some_and(|origin| !on_boundaries(text, origin))
    {
        return Err("origin range splits a character");
    }
    if answer.items.is_empty() {
        return Ok(None);
    }
    Ok(Some(answer))
}

fn on_boundaries(text: &Rope, range: &Range<usize>) -> bool {
    text.is_char_boundary(range.start) && text.is_char_boundary(range.end)
}

/// Locations grouped by file, in the order their files first appear, each group sorted by
/// position and without duplicates. At most [`MAX_LOCATIONS`] in total.
pub fn group_by_file(items: Vec<Location>) -> Vec<(String, Vec<Range<usize>>)> {
    let mut groups: Vec<(String, Vec<Range<usize>>)> = Vec::new();
    let mut index = std::collections::HashMap::new();
    for item in items.into_iter().take(MAX_LOCATIONS) {
        let slot = *index.entry(item.path.clone()).or_insert_with(|| {
            groups.push((item.path, Vec::new()));
            groups.len() - 1
        });
        if let Some((_, ranges)) = groups.get_mut(slot) {
            ranges.push(item.range);
        }
    }
    for (_, ranges) in &mut groups {
        ranges.sort_by_key(|range| (range.start, range.end));
        ranges.dedup();
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(path: &str, range: Range<usize>) -> Location {
        Location {
            path: path.into(),
            range,
        }
    }

    #[test]
    #[expect(
        clippy::single_range_in_vec_init,
        reason = "a file can have one location"
    )]
    fn references_group_by_file_in_first_seen_order_sorted_and_unique() {
        let groups = group_by_file(vec![
            location("/b.rs", 9..10),
            location("/a.rs", 4..5),
            location("/b.rs", 1..2),
            location("/b.rs", 9..10),
        ]);
        assert_eq!(
            groups,
            vec![
                ("/b.rs".to_owned(), vec![1..2, 9..10]),
                ("/a.rs".to_owned(), vec![4..5]),
            ]
        );
    }

    #[test]
    fn empty_answers_and_split_origins_are_handled() {
        let text = Rope::from("héllo");
        assert_eq!(check_locations(None, &text), Ok(None));
        assert_eq!(check_locations(Some(Locations::default()), &text), Ok(None));
        let mut answer = Locations::new(vec![location("/a", 0..1)]);
        answer.origin = Some(0..2);
        assert!(check_locations(Some(answer.clone()), &text).is_err());
        answer.origin = Some(0..3);
        assert_eq!(
            check_locations(Some(answer.clone()), &text),
            Ok(Some(answer))
        );
    }
}
