//! Open Markdown Preview starts at what the editor shows; checks the position, not render counts.

use creso_core::DocumentId;
use creso_kit::component::input::Position;
use creso_kit::{TestAppContext, VisualTestContext};

use super::super::fixture::{Harness, OpenFile, sandbox_home};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_preview_opens_where_the_editor_is(cx: &TestAppContext) {
    let harness = Harness::boot("markdown_position", OpenFile::Main, cx);
    for first_line in [0, 2_400] {
        let name = format!("projects/markdown_position/from-{first_line}.md");
        let file = sandbox_home().join(name);
        // Long enough to be parsed after the preview is drawn for the first time.
        let text = "A paragraph of the text\n\n".repeat(2_000);
        assert!(std::fs::write(&file, text).is_ok());
        harness.update_workspace(cx, |ws, window, cx| {
            ws.open_paths_async(vec![file], window, cx);
        });
        cx.run_until_parked();
        let source = harness.read_workspace(cx, |ws, _| ws.active_focused_doc_id());
        assert!(source.is_some(), "the file did not open");
        let source = source.unwrap_or(DocumentId::new(0));

        // The second and third time, the preview is open already.
        for line in [first_line, 1_000, 3_000] {
            let (editor, preview) = open_preview(&harness, cx, source, line);
            assert!(
                line == 0 || editor.is_some_and(|top| top > 0),
                "the editor did not scroll to {line}"
            );
            // An empty line in the editor is followed by the paragraph the preview starts with.
            assert!(
                editor
                    .zip(preview)
                    .is_some_and(|(editor, preview)| preview.abs_diff(editor) <= 1),
                "line {line}: the editor starts at {editor:?}, the preview at {preview:?}"
            );
        }
    }
}

/// Puts the caret on `line` of `source` and opens the preview. Returns the lines at the top of the
/// editor and of the preview.
fn open_preview(
    harness: &Harness,
    cx: &TestAppContext,
    source: DocumentId,
    line: u32,
) -> (Option<usize>, Option<usize>) {
    let draw = || {
        let mut window = VisualTestContext::from_window(harness.window, cx);
        for _ in 0..4 {
            window.update(|window, _| window.refresh());
            window.run_until_parked();
        }
    };
    harness.update_workspace(cx, |ws, window, cx| {
        let pane = ws.layout.focused_pane();
        ws.select_tab_in_pane(pane, source, window, cx);
    });
    draw();
    harness.update_focused_editor(cx, |editor, window, cx| {
        editor.set_cursor_position(Position::new(line, 0), window, cx);
    });
    draw();
    let mut top = None;
    harness.update_focused_editor(cx, |editor, _, _| {
        top = editor.visible_row_range().map(|rows| rows.start);
    });
    harness.update_workspace(cx, |ws, window, cx| {
        let pane = ws.layout.focused_pane();
        if let Some(preview) = ws.markdown_preview_action(pane, source) {
            ws.on_open_markdown_preview(&preview, window, cx);
        }
    });
    draw();
    let preview = harness.read_workspace(cx, |ws, cx| ws.previewed_line(source, cx));
    (top, preview)
}
