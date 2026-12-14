//! Lightweight Go-to-Definition (`Cmd+Click` / `F12`), hover preview, and multi-target picker.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::str::FromStr as _;
use std::sync::{Arc, RwLock};

use creso_core::{DocumentId, LanguageId};
use creso_projects::{DefinitionTarget, SymbolIndex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    DefinitionProvider, HoverProvider, Rope, RopeExt as _, ShowDocumentHandler,
};
use gpui_kit::{
    App, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Result, ScrollHandle, StatefulInteractiveElement, Styled, Task, WeakEntity, Window, div, px,
};
use lsp_types::{
    Hover, HoverContents, LocationLink, MarkupContent, MarkupKind, Position, Range as LspRange, Uri,
};

use crate::editor_urls::{
    immediate_url_hover_at, open_link_shortcut_label, url_definition_at, url_definition_hover,
    url_hover_at, url_hover_label,
};
use crate::modals::{ActiveModal, modal_card};
use crate::workspace::CresoWorkspace;

/// Synthetic URI emitted when multiple equally ranked definitions require user disambiguation.
pub(crate) const AMBIGUOUS_PICKER_URI: &str = "creso-symbol://pick";

/// Score lead required to jump straight to the top definition without asking the user to pick.
const UNAMBIGUOUS_SCORE_GAP: i32 = 200;

/// Code navigation state of a window: the background project symbol index, a pending ambiguous
/// Go-to-Definition, and the Go Back / Go Forward history.
#[derive(Default)]
pub(crate) struct SymbolIndexState {
    pub(crate) index: Arc<RwLock<SymbolIndex>>,
    pub(crate) task: Option<Task<()>>,
    pub(crate) dirty: bool,
    pub(crate) pending_paths: HashSet<PathBuf>,
    pub(crate) pending_pick: Option<(String, Vec<DefinitionTarget>)>,
    /// The extension that found the pending targets; `None` for the symbol index.
    pub(crate) pending_pick_source: Option<gpui_kit::SharedString>,
    /// The running Find References or Rename Symbol request.
    pub(crate) navigation: crate::language_tools::navigation::NavigationState,
    /// Where the caret was before each jump, across all panes (see `workspace::navigation`).
    pub(crate) history: creso_core::nav_history::NavHistory,
}

/// Combined URL + lightweight project symbol provider installed on every code editor.
pub(crate) struct EditorNavigationProvider {
    doc_id: DocumentId,
    workspace: WeakEntity<CresoWorkspace>,
    /// Answers of the language tool, so ⌘-hover asks once per position and revision.
    cache: crate::language_tools::navigation::definition::SharedCache,
}

impl std::fmt::Debug for EditorNavigationProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorNavigationProvider")
            .field("doc_id", &self.doc_id)
            .finish_non_exhaustive()
    }
}

impl EditorNavigationProvider {
    /// Creates a shared navigation provider bound to `doc_id` inside `workspace`.
    pub(crate) fn new(doc_id: DocumentId, workspace: WeakEntity<CresoWorkspace>) -> Rc<Self> {
        Rc::new(Self {
            doc_id,
            workspace,
            cache: Rc::default(),
        })
    }

    fn snapshot_context(
        &self,
        cx: &App,
    ) -> Option<(Arc<RwLock<SymbolIndex>>, Option<PathBuf>, LanguageId)> {
        let entity = self.workspace.upgrade()?;
        let ws = entity.read(cx);
        if !ws.config.symbol_navigation {
            return None;
        }
        let doc = ws.tabs.document(self.doc_id)?;
        Some((
            Arc::clone(&ws.symbols.index),
            doc.path().map(Path::to_path_buf),
            doc.language(),
        ))
    }
}

impl DefinitionProvider for EditorNavigationProvider {
    fn immediate_definition(&self, text: &Rope, offset: usize) -> Option<LocationLink> {
        url_definition_at(text, offset)
    }

    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        if let Some(link) = self.immediate_definition(text, offset) {
            return Task::ready(Ok(vec![link]));
        }
        let index = Self {
            doc_id: self.doc_id,
            workspace: self.workspace.clone(),
            cache: Rc::clone(&self.cache),
        };
        let fallback = move |text: &Rope, cx: &mut App| index.index_definitions(text, offset, cx);
        crate::language_tools::navigation::definition::definitions(
            &self.workspace,
            self.doc_id,
            &self.cache,
            text,
            offset,
            fallback,
            cx,
        )
        .unwrap_or_else(|| self.index_definitions(text, offset, cx))
    }
}

impl EditorNavigationProvider {
    /// Definitions from the project symbol index.
    fn index_definitions(
        &self,
        text: &Rope,
        offset: usize,
        cx: &App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let Some((index, current_file, language)) = self.snapshot_context(cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        if !creso_projects::is_symbol_indexable_language(language)
            || text.len() > creso_core::MAX_SYMBOL_NAVIGATION_BYTES
        {
            return Task::ready(Ok(Vec::new()));
        }
        let rope_for_bg = text.clone();
        let text_clone = text.clone();
        let workspace = self.workspace.clone();

        cx.spawn(async move |cx| {
            let resolved = cx
                .background_executor()
                .spawn(async move {
                    let source = rope_for_bg.to_string();
                    let guard = index.read().ok()?;
                    guard.resolve_definition(current_file.as_deref(), &source, offset, language)
                })
                .await;

            let Some((range, targets)) = resolved else {
                return Ok(Vec::new());
            };
            let Some(first) = targets.first() else {
                return Ok(Vec::new());
            };

            let origin = lsp_range_for_bytes(&text_clone, &range);

            if is_ambiguous_definition(&targets) {
                let symbol = first.name.clone();
                let _ = workspace.update(cx, |ws, _| {
                    ws.symbols.pending_pick = Some((symbol, targets));
                    ws.symbols.pending_pick_source = None;
                });
                if let Ok(uri) = Uri::from_str(AMBIGUOUS_PICKER_URI) {
                    return Ok(vec![LocationLink {
                        origin_selection_range: Some(origin),
                        target_uri: uri,
                        target_range: LspRange::new(Position::new(0, 0), Position::new(0, 0)),
                        target_selection_range: LspRange::new(
                            Position::new(0, 0),
                            Position::new(0, 0),
                        ),
                    }]);
                }
                return Ok(Vec::new());
            }

            let Some(uri) = path_to_file_uri(&first.path) else {
                return Ok(Vec::new());
            };
            let pos = Position::new(
                u32::try_from(first.line.saturating_sub(1)).unwrap_or(0),
                u32::try_from(first.column.saturating_sub(1)).unwrap_or(0),
            );
            let target_range = LspRange::new(pos, pos);
            Ok(vec![LocationLink {
                origin_selection_range: Some(origin),
                target_uri: uri,
                target_range,
                target_selection_range: target_range,
            }])
        })
    }
}

impl HoverProvider for EditorNavigationProvider {
    fn use_hover_tooltip(&self, hover: &Hover) -> bool {
        url_hover_label(hover).is_some()
    }

    fn definition_hover_tooltip(&self, location: &LocationLink, cx: &App) -> Option<Hover> {
        url_definition_hover(location, open_link_shortcut_label(cx))
    }

    fn immediate_hover(&self, text: &Rope, offset: usize, cx: &App) -> Option<Hover> {
        immediate_url_hover_at(text, offset, cx)
    }

    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        use crate::language_tools::hover::{HoverRequest, from_tool, request};
        match request(&self.workspace, self.doc_id, offset, cx) {
            HoverRequest::Ready(hover) => Task::ready(Ok(Some(hover))),
            HoverRequest::None => self.navigation_hover(text, offset, cx),
            HoverRequest::Pending(answer) => {
                let fallback = self.navigation_hover(text, offset, cx);
                cx.spawn(async move |_| match answer.recv().await {
                    Ok(Some(hover)) => Ok(Some(from_tool(hover))),
                    _ => fallback.await,
                })
            }
        }
    }
}

impl EditorNavigationProvider {
    /// URL and project symbol hover, after language tools had nothing to say.
    fn navigation_hover(
        &self,
        text: &Rope,
        offset: usize,
        cx: &App,
    ) -> Task<Result<Option<Hover>>> {
        if let Some(url_hover) = url_hover_at(text, offset, cx) {
            return Task::ready(Ok(Some(url_hover)));
        }

        let Some((index, current_file, language)) = self.snapshot_context(cx) else {
            return Task::ready(Ok(None));
        };
        if !creso_projects::is_symbol_indexable_language(language)
            || text.len() > creso_core::MAX_SYMBOL_NAVIGATION_BYTES
        {
            return Task::ready(Ok(None));
        }
        let rope_for_bg = text.clone();
        let text_clone = text.clone();
        let shortcut = open_link_shortcut_label(cx);

        cx.spawn(async move |cx| {
            let resolved = cx
                .background_executor()
                .spawn(async move {
                    let source = rope_for_bg.to_string();
                    let guard = index.read().ok()?;
                    guard.resolve_definition(current_file.as_deref(), &source, offset, language)
                })
                .await;

            let Some((range, targets)) = resolved else {
                return Ok(None);
            };
            let Some(first) = targets.first() else {
                return Ok(None);
            };

            let extra = if targets.len() > 1 {
                format!(" (+{} more)", targets.len() - 1)
            } else {
                String::new()
            };
            let clean_sig = first.signature.replace('`', "'");
            let markdown = format!(
                "`{clean_sig}`\n\n{}:{}{extra} · **{shortcut}**",
                first.relative_path, first.line
            );
            Ok(Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: markdown,
                }),
                range: Some(lsp_range_for_bytes(&text_clone, &range)),
            }))
        })
    }
}

/// Builds the editor `show_document` hook that opens cross-file Go-to-Definition targets
/// or shows the disambiguation picker when multiple definitions match equally.
pub(crate) fn show_document_handler(workspace: WeakEntity<CresoWorkspace>) -> ShowDocumentHandler {
    // The hook runs inside the editor's update. Both branches act once it ends, so a jump can
    // read the editor's caret for Go Back.
    Rc::new(move |params, window, cx| {
        let uri_str = params.uri.as_str();
        let workspace = workspace.clone();
        if uri_str == AMBIGUOUS_PICKER_URI {
            window.defer(cx, move |window, cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    ws.open_pending_definition_picker(window, cx);
                });
            });
            return true;
        }
        let Some(path) = file_uri_to_path(uri_str) else {
            return false;
        };
        let (line, col) = params.selection.map_or((1usize, 1usize), |sel| {
            (
                usize::try_from(sel.start.line).unwrap_or(0) + 1,
                usize::try_from(sel.start.character).unwrap_or(0) + 1,
            )
        });
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |ws, cx| {
                ws.open_file_at_location(path, line, col, window, cx);
            });
        });
        true
    })
}

/// Returns `true` when the top two candidates are too close in score to jump unambiguously.
pub(crate) fn is_ambiguous_definition(targets: &[DefinitionTarget]) -> bool {
    let (Some(first), Some(second)) = (targets.first(), targets.get(1)) else {
        return false;
    };
    first.score.saturating_sub(second.score) < UNAMBIGUOUS_SCORE_GAP
}

fn lsp_range_for_bytes(text: &Rope, range: &Range<usize>) -> LspRange {
    LspRange::new(
        text.offset_to_position(range.start),
        text.offset_to_position(range.end),
    )
}

/// Encodes an absolute filesystem path into a valid `file://` [`Uri`].
pub(crate) fn path_to_file_uri(path: &Path) -> Option<Uri> {
    let raw = path.to_str()?;
    let mut encoded = String::with_capacity(raw.len() + 16);
    encoded.push_str("file://");
    if !raw.starts_with('/') {
        encoded.push('/');
    }
    for byte in raw.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~');
        if keep {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut encoded, "%{byte:02X}");
        }
    }
    Uri::from_str(&encoded).ok()
}

/// Decodes a `file://` URI string back into a local [`PathBuf`].
pub(crate) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut idx = 0usize;
    while idx < raw.len() {
        let b = *raw.get(idx)?;
        if b == b'%'
            && let (Some(&hi), Some(&lo)) = (raw.get(idx + 1), raw.get(idx + 2))
            && let (Some(h), Some(l)) = (hex_nibble(hi), hex_nibble(lo))
        {
            bytes.push((h << 4) | l);
            idx += 3;
            continue;
        }
        bytes.push(b);
        idx += 1;
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

impl CresoWorkspace {
    /// Opens the definition disambiguation modal for previously resolved ambiguous targets.
    pub(crate) fn open_pending_definition_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((symbol, targets)) = self.symbols.pending_pick.take() else {
            return;
        };
        if targets.is_empty() {
            return;
        }
        if targets.len() == 1
            && let Some(only) = targets.first()
        {
            self.open_file_at_location(only.path.clone(), only.line, only.column, window, cx);
            return;
        }
        let focus_handle = cx.focus_handle();
        let modal = ActiveModal::DefinitionPicker {
            symbol,
            targets,
            source: self.symbols.pending_pick_source.take(),
            selected_index: 0,
            scroll: ScrollHandle::new(),
            focus_handle: focus_handle.clone(),
        };
        self.present_modal(modal, Some(focus_handle), window, cx);
    }

    /// Intercepts keyboard navigation while the Definition Picker modal is open so arrow keys,
    /// Enter, and Escape control the modal instead of the background editor.
    pub(crate) fn handle_definition_picker_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if !matches!(
            self.modal.active,
            Some(ActiveModal::DefinitionPicker { .. })
        ) {
            return false;
        }
        let no_mods = !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform;
        if !no_mods {
            return false;
        }
        match event.keystroke.key.as_str() {
            "up" => {
                self.move_modal_selection(-1, window, cx);
                cx.stop_propagation();
                window.prevent_default();
                true
            }
            "down" => {
                self.move_modal_selection(1, window, cx);
                cx.stop_propagation();
                window.prevent_default();
                true
            }
            "enter" => {
                self.confirm_definition_picker(window, cx);
                cx.stop_propagation();
                window.prevent_default();
                true
            }
            "escape" => {
                self.dismiss_modal(window, cx);
                cx.stop_propagation();
                window.prevent_default();
                true
            }
            _ => false,
        }
    }

    /// Confirms the highlighted target inside the Definition Picker modal.
    pub(crate) fn confirm_definition_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let target = match &self.modal.active {
            Some(ActiveModal::DefinitionPicker {
                targets,
                selected_index,
                ..
            }) => targets
                .get((*selected_index).min(targets.len().saturating_sub(1)))
                .cloned(),
            _ => None,
        };
        self.dismiss_modal(window, cx);
        if let Some(target) = target {
            self.open_file_at_location(target.path, target.line, target.column, window, cx);
        }
    }

    /// Renders the centered Go-to-Definition picker card using the shared modal shell.
    pub(crate) fn render_definition_picker_card(
        symbol: &str,
        targets: &[DefinitionTarget],
        source: Option<&gpui_kit::SharedString>,
        selected_index: usize,
        scroll: &ScrollHandle,
        focus_handle: &FocusHandle,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let clamped_selected = selected_index.min(targets.len().saturating_sub(1));

        let mut list = div()
            .id("definition-picker-list")
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .max_h(px(400.0))
            .overflow_y_scroll()
            .track_scroll(scroll);

        for (idx, target) in targets.iter().enumerate() {
            list = list.child(Self::render_definition_picker_row(
                idx,
                target,
                source,
                idx == clamped_selected,
                cx,
            ));
        }

        let title = format!("Go to Definition — {symbol}");
        let subtitle = format!("{} definitions · ↑↓ Enter · Esc", targets.len());
        modal_card(
            "definition-picker-card",
            760.0,
            title,
            Some(subtitle),
            Some(focus_handle),
            cx,
        )
        .child(list)
    }

    fn render_definition_picker_row(
        idx: usize,
        target: &DefinitionTarget,
        source: Option<&gpui_kit::SharedString>,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let selected_text = theme.sidebar_accent_foreground;
        let default_text = theme.popover_foreground;
        let muted = theme.muted_foreground;
        let accent = theme.primary;
        let path = target.path.clone();
        let line = target.line;
        let col = target.column;

        let rel_path = Path::new(&target.relative_path);
        let file_name = rel_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&target.relative_path);
        let parent_dir = rel_path
            .parent()
            .and_then(Path::to_str)
            .filter(|p| !p.is_empty())
            .unwrap_or("")
            .to_owned();

        div()
            .id(("def-pick-row", idx))
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                selected_surface
            } else {
                theme.popover
            })
            .text_color(if is_selected {
                selected_text
            } else {
                default_text
            })
            .hover(move |s| s.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.dismiss_modal(window, cx);
                this.open_file_at_location(path.clone(), line, col, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(accent.opacity(0.16))
                                    .text_xs()
                                    .text_color(accent)
                                    .child(
                                        source.map_or_else(
                                            || target.kind.badge().into(),
                                            Clone::clone,
                                        ),
                                    ),
                            )
                            .child(div().text_sm().child(format!("{file_name}:{line}"))),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(parent_dir),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(if is_selected { selected_text } else { muted })
                    .truncate()
                    .child(target.signature.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::PathBuf;

    use creso_projects::{DefinitionTarget, SymbolKind};

    use super::{file_uri_to_path, is_ambiguous_definition, path_to_file_uri};

    #[test]
    fn file_uri_roundtrips_spaces_and_unicode() -> Result<(), Box<dyn Error>> {
        let path = PathBuf::from("/Users/dev/My Project/Überblick/OrderService.php");
        let uri = path_to_file_uri(&path).ok_or("failed to encode URI")?;
        let decoded = file_uri_to_path(uri.as_str()).ok_or("failed to decode URI")?;
        assert_eq!(decoded, path);
        Ok(())
    }

    #[test]
    fn ambiguity_check_respects_score_gap() {
        let make = |score| DefinitionTarget {
            path: PathBuf::from("/tmp/a.php"),
            relative_path: String::from("a.php"),
            line: 1,
            column: 1,
            name: String::from("run"),
            signature: String::from("public function run()"),
            kind: SymbolKind::Method,
            score,
        };
        assert!(!is_ambiguous_definition(&[make(500)]));
        assert!(!is_ambiguous_definition(&[make(1000), make(500)]));
        assert!(is_ambiguous_definition(&[make(520), make(500)]));
    }
}
