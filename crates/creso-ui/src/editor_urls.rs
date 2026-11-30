//! Cmd/Ctrl-clickable URLs in Markdown and plain-text editors via the LSP definition path.

use std::rc::Rc;

use creso_core::url_at_offset_in_line;
use gpui_kit::component::input::{DefinitionProvider, Rope, RopeExt as _};
use gpui_kit::{App, Result, Task, Window};
use lsp_types::{LocationLink, Position, Range as LspRange};
use tracing::debug;

/// Opens detected buffer URLs through the editor's go-to-definition / Cmd-click pipeline.
#[derive(Debug, Default)]
pub(crate) struct BufferUrlDefinitionProvider;

impl BufferUrlDefinitionProvider {
    /// Shared provider instance for Markdown / plain-text buffers.
    pub(crate) fn shared() -> Rc<Self> {
        Rc::new(Self)
    }
}

impl DefinitionProvider for BufferUrlDefinitionProvider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        Task::ready(Ok(definitions_for_offset(text, offset)))
    }
}

fn definitions_for_offset(text: &Rope, offset: usize) -> Vec<LocationLink> {
    let offset = offset.min(text.len());
    let point = text.offset_to_point(offset);
    let line_start = text.line_start_offset(point.row);
    let line_end = text.line_end_offset(point.row);
    let line = text.slice(line_start..line_end.min(text.len())).to_string();
    let Some(detected) = url_at_offset_in_line(&line, line_start, offset) else {
        return Vec::new();
    };
    let Ok(target_uri) = detected.open_url.parse() else {
        debug!(url = %detected.open_url, "skipping unparseable editor URL");
        return Vec::new();
    };
    let origin = LspRange::new(
        text.offset_to_position(detected.range.start),
        text.offset_to_position(detected.range.end),
    );
    vec![LocationLink {
        origin_selection_range: Some(origin),
        target_uri,
        target_range: LspRange::new(Position::new(0, 0), Position::new(0, 0)),
        target_selection_range: LspRange::new(Position::new(0, 0), Position::new(0, 0)),
    }]
}

/// Whether an editor syntax key should install the URL definition provider.
#[must_use]
pub(crate) fn syntax_supports_editor_urls(syntax_key: &str) -> bool {
    matches!(syntax_key, "markdown" | "text")
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::definitions_for_offset;
    use gpui_kit::component::input::Rope;

    #[test]
    fn builds_external_location_for_bare_url() -> Result<(), Box<dyn Error>> {
        let rope = Rope::from("open https://example.com/docs now");
        let offset = rope
            .to_string()
            .find("example")
            .ok_or_else(|| "missing example fixture offset".to_owned())?;
        let links = definitions_for_offset(&rope, offset);
        assert_eq!(links.len(), 1);
        let link = links
            .first()
            .ok_or_else(|| "expected location link".to_owned())?;
        assert_eq!(link.target_uri.to_string(), "https://example.com/docs");
        let origin = link
            .origin_selection_range
            .as_ref()
            .ok_or_else(|| "expected origin range".to_owned())?;
        assert_eq!(origin.start.line, 0);
        assert_eq!(origin.start.character, 5);
        assert_eq!(origin.end.character, 29);
        Ok(())
    }

    #[test]
    fn returns_empty_when_offset_misses_url() {
        let rope = Rope::from("no url here");
        assert_eq!(definitions_for_offset(&rope, 3), []);
    }
}
