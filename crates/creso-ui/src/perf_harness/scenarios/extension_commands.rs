//! Commands of a real extension process (the SDK's Text Tools example) on the open document.
use creso_kit::component::input::Undo;

use super::extension_fixture::{Extension, Fixture, wait};
use super::*;

const TEXT_TOOLS: &str = "example.text-tools";

fn run(h: &Harness, cx: &TestAppContext, command: &str) {
    h.update_workspace(cx, |ws, window, cx| {
        ws.run_addon_command(TEXT_TOOLS, command.to_owned(), window, cx);
    });
}

fn sorted(text: &str) -> String {
    let body = text.strip_suffix('\n').unwrap_or(text);
    let mut lines: Vec<&str> = body.split('\n').collect();
    lines.sort_unstable();
    let end = if body.len() < text.len() { "\n" } else { "" };
    lines.join("\n") + end
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_command_edits_the_document_in_one_undo_step(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::TextTools]);
    let h = Harness::boot("extension_commands", OpenFile::Main, cx);
    h.focus_editor(cx);
    let original = h.focused_text(cx);
    let expected = sorted(&original);
    assert_ne!(original, expected);

    run(&h, cx, "sort-lines");
    wait(cx, "the sorted lines", || h.focused_text(cx) == expected);
    cx.dispatch_action(h.window, Undo);
    assert_eq!(h.focused_text(cx), original);

    // The text changes while the command runs, so its edits no longer fit.
    h.update_workspace(cx, |ws, window, cx| {
        ws.run_addon_command(TEXT_TOOLS, "sort-lines".into(), window, cx);
        let editor = ws
            .active_focused_doc_id()
            .and_then(|id| ws.editors.get(&id))
            .map(|slot| slot.state.clone());
        if let Some(editor) = editor {
            editor.update(cx, |state, cx| state.insert("typed ", window, cx));
        }
    });
    assert_eq!(h.focused_text(cx), format!("typed {original}"));
}
