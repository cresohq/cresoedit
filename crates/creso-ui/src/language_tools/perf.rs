//! Test hooks for the render-count scenarios: a diagnostics source, a color tool and a
//! decorating tool without a process.

use std::sync::Arc;

use creso_extension_api::language::{ColorDecoration, Diagnostic, Report, Severity, TextScope};
use creso_extensions::language_tools::LanguageTools;
use creso_extensions::session::SessionProgram;
use gpui_kit::Context;
use gpui_kit::component::input::RopeExt as _;

use super::editor_tools::{Attach, EditorTools};
use crate::workspace::CresoWorkspace;

/// Gives the focused editor a language tool that reported a warning on each of its first lines,
/// as if an extension had answered. Its messages go nowhere. Returns whether an editor had focus.
pub(crate) fn attach_fake_source(
    ws: &mut CresoWorkspace,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(slot) = ws
        .active_focused_doc_id()
        .and_then(|doc_id| ws.editors.get_mut(&doc_id))
    else {
        return false;
    };
    let Ok(host) = LanguageTools::new(
        0,
        "test.perf",
        SessionProgram::from_binary(Vec::<u8>::new()),
        &[],
        Arc::default(),
    ) else {
        return false;
    };
    // The queue is dropped at once, so messages to the extension fail quietly.
    let (commands, _) = async_channel::unbounded();
    let text = slot.state.read(cx).text().clone();
    let mut tools = EditorTools::new(
        Attach {
            document: 1,
            host: Arc::new(host),
            extension: Arc::from("Perf"),
            commands,
            scope: TextScope::Full,
            length: text.len(),
            tool: "perf".into(),
            colors: false,
        },
        &slot.state,
        cx,
    );
    let problems = (0..text.lines_len().min(200))
        .map(|row| Diagnostic {
            range: text.line_start_offset(row)..text.line_end_offset(row),
            severity: if row % 2 == 0 {
                Severity::Warning
            } else {
                Severity::Error
            },
            message: "Perf problem".into(),
            code: None,
            fixes: Vec::new(),
        })
        .collect();
    let revision = tools.diagnostics.revision();
    tools.diagnostics.accept(revision, Report::new(problems));
    tools.redraw(cx);
    tools.opened(cx.background_executor().now());
    slot.language = Some(tools);
    true
}

/// Problems the focused editor shows.
pub(crate) fn focused_problems(ws: &CresoWorkspace) -> usize {
    ws.active_focused_doc_id()
        .and_then(|doc_id| ws.editors.get(&doc_id))
        .and_then(|slot| slot.language.as_ref())
        .map_or(0, |tools| tools.diagnostics.items().len())
}

/// Gives the focused editor a color tool that reported a color on each of its first lines, as if
/// the Color Picker had answered, so the swatches are drawn. Its messages go nowhere. Returns
/// whether an editor had focus.
pub(crate) fn attach_fake_colors(
    ws: &mut CresoWorkspace,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(slot) = ws
        .active_focused_doc_id()
        .and_then(|doc_id| ws.editors.get_mut(&doc_id))
    else {
        return false;
    };
    let Ok(host) = LanguageTools::new(
        0,
        "test.colors",
        SessionProgram::from_binary(Vec::<u8>::new()),
        &[],
        Arc::default(),
    ) else {
        return false;
    };
    let (commands, _) = async_channel::unbounded();
    let text = slot.state.read(cx).text().clone();
    let mut tools = EditorTools::new(
        Attach {
            document: 2,
            host: Arc::new(host),
            extension: Arc::from("Perf colors"),
            commands,
            scope: TextScope::Full,
            length: text.len(),
            tool: "colors".into(),
            colors: true,
        },
        &slot.state,
        cx,
    );
    // The first character of each line stands in for a literal: swatches need no real color.
    // The first line stays free, so the color under the cursor does not change while typing.
    let colors = (1..text.lines_len().min(200))
        .map(|row| text.line_start_offset(row)..text.line_end_offset(row))
        .filter(|range| !range.is_empty())
        .map(|range| ColorDecoration {
            range: range.start..range.start + 1,
            rgba: [200, 80, 40, 255],
        })
        .collect();
    let revision = tools.diagnostics.revision();
    tools.accept(revision, Report::colors(colors), false);
    tools.opened(cx.background_executor().now());
    slot.color_tools = Some(tools);
    cx.notify();
    true
}

/// Colors the focused editor shows.
pub(crate) fn focused_colors(ws: &CresoWorkspace) -> usize {
    ws.active_focused_doc_id()
        .and_then(|doc_id| ws.editors.get(&doc_id))
        .and_then(super::colors::colors_of)
        .map_or(0, <[ColorDecoration]>::len)
}

/// Gives the focused editor a tool that published a few thousand decorations, as if an extension
/// had answered: a gutter flag on every line, a highlight on every third line and a hint at the
/// end of every second line. Returns how many items it shows, or `None` without a focused editor.
pub(crate) fn attach_fake_decorations(
    ws: &mut CresoWorkspace,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Option<usize> {
    use creso_extension_api::language::decorations::{
        DecorationItems, DecorationSet, GutterIcon, GutterMark, Highlight, HintSide, InlineHint,
        Tone,
    };
    let slot = ws
        .active_focused_doc_id()
        .and_then(|doc_id| ws.editors.get_mut(&doc_id))?;
    let host = LanguageTools::new(
        0,
        "test.decorations",
        SessionProgram::from_binary(Vec::<u8>::new()),
        &[],
        Arc::default(),
    )
    .ok()?;
    let (commands, _) = async_channel::unbounded();
    let text = slot.state.read(cx).text().clone();
    let mut tools = EditorTools::new(
        Attach {
            document: 3,
            host: Arc::new(host),
            extension: Arc::from("Perf decorations"),
            commands,
            scope: TextScope::Full,
            length: text.len(),
            tool: "decorations".into(),
            colors: false,
        },
        &slot.state,
        cx,
    );
    let mut decorations = super::decorations::EditorDecorations::new(
        "test.decorations",
        &slot.state,
        text.clone(),
        cx,
    );
    let rows = text.lines_len().min(3_000);
    let set = |id: &str, items| DecorationSet {
        id: id.into(),
        title: None,
        command: None,
        items,
    };
    let sets = vec![
        set(
            "flags",
            DecorationItems::Gutter(
                (0..rows)
                    .map(|line| GutterMark {
                        line,
                        icon: GutterIcon::Flag,
                        tone: Tone::Warning,
                        tooltip: None,
                        id: None,
                    })
                    .collect(),
            ),
        ),
        set(
            "lines",
            DecorationItems::Background(
                (0..rows)
                    .step_by(3)
                    .map(|row| text.line_start_offset(row)..text.line_end_offset(row))
                    .filter(|range| !range.is_empty())
                    .map(|range| Highlight {
                        range,
                        tone: Tone::Success,
                    })
                    .collect(),
            ),
        ),
        set(
            "hints",
            DecorationItems::InlineHint(
                (1..rows)
                    .step_by(2)
                    .map(|row| InlineHint {
                        offset: text.line_end_offset(row),
                        text: "hint".into(),
                        side: HintSide::After,
                        tone: Tone::Muted,
                        tooltip: None,
                        id: None,
                    })
                    .collect(),
            ),
        ),
    ];
    let count = sets.iter().map(|set| set.items.len()).sum();
    if !decorations.accept(sets, |_| false) {
        return None;
    }
    decorations.redraw(&slot.state, cx);
    tools.decorations = Some(decorations);
    tools.opened(cx.background_executor().now());
    slot.language = Some(tools);
    cx.notify();
    Some(count)
}

/// Decoration items the focused editor shows.
pub(crate) fn focused_decorations(ws: &CresoWorkspace) -> usize {
    ws.active_focused_doc_id()
        .and_then(|doc_id| ws.editors.get(&doc_id))
        .and_then(|slot| slot.language.as_ref())
        .and_then(|tools| tools.decorations.as_ref())
        .map_or(0, |decorations| {
            decorations
                .shared()
                .model
                .sets()
                .iter()
                .map(|set| set.items().len())
                .sum()
        })
}

/// Which navigation overlay a window shows: `references`, `rename-input` or `rename-preview`.
#[cfg(not(target_os = "linux"))]
pub(crate) fn navigation_overlay(ws: &CresoWorkspace) -> Option<&'static str> {
    use super::navigation::NavigationModal;
    match ws.modal.active.as_ref()? {
        crate::modals::ActiveModal::Navigation(NavigationModal::References { .. }) => {
            Some("references")
        }
        crate::modals::ActiveModal::Navigation(NavigationModal::RenameInput { .. }) => {
            Some("rename-input")
        }
        crate::modals::ActiveModal::Navigation(NavigationModal::RenamePreview { .. }) => {
            Some("rename-preview")
        }
        _ => None,
    }
}

/// Whether the tool that follows the focused editor offers definitions, references and rename.
#[cfg(not(target_os = "linux"))]
pub(crate) fn focused_offers_navigation(ws: &CresoWorkspace) -> bool {
    use creso_extensions::language_tools::Navigation;
    ws.active_focused_doc_id().is_some_and(|doc_id| {
        super::navigation::offers(ws, doc_id, Some(Navigation::Definition))
            && super::navigation::offers(ws, doc_id, Some(Navigation::References))
            && super::navigation::offers(ws, doc_id, None)
    })
}
