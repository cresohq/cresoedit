//! **Open** in the Git panel shows a file at its first change. Checks state, not render counts.
#![expect(
    clippy::panic,
    clippy::disallowed_methods,
    reason = "test scenario: changes a committed file on disk"
)]

use creso_kit::TestAppContext;
use creso_kit::component::input::Position;

use super::super::fixture::{Harness, OpenFile, sandbox_home};
use crate::actions::GoBack;

const FILE: &str = "src/long.rs";
/// Zero-based line that differs from the commit.
const CHANGED: usize = 700;

fn open(harness: &Harness, file: &str, cx: &TestAppContext) {
    harness.update_workspace(cx, |ws, window, cx| {
        let Some(root) = ws.root_git_repo_root() else {
            panic!("no repository");
        };
        ws.open_git_file_in_editor(&root, file, window, cx);
    });
    cx.run_until_parked();
}

fn line(harness: &Harness, cx: &TestAppContext) -> usize {
    let mut line = 0;
    harness.update_focused_editor(cx, |state, _, _| line = state.cursor_position().line);
    usize::try_from(line).unwrap_or(usize::MAX)
}

fn move_to(harness: &Harness, line: u32, cx: &TestAppContext) {
    harness.update_focused_editor(cx, |state, window, cx| {
        state.set_cursor_position(Position::new(line, 0), window, cx);
    });
    cx.run_until_parked();
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn open_in_the_git_panel_shows_the_first_change(cx: &mut TestAppContext) {
    let harness = Harness::boot("git_open_at_change", OpenFile::Main, cx);
    let path = sandbox_home()
        .join("projects/git_open_at_change")
        .join(FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{err}"));
    let mut lines: Vec<&str> = text.lines().collect();
    for changed in [CHANGED, CHANGED + 100] {
        let Some(line) = lines.get_mut(changed) else {
            panic!("the file has no line {changed}");
        };
        *line = "// changed";
    }
    let written = std::fs::write(&path, lines.join("\n") + "\n");
    assert!(written.is_ok(), "{written:?}");

    open(&harness, FILE, cx);
    assert_eq!(line(&harness, cx), CHANGED, "a newly opened file");

    // The file is open already: a caret elsewhere goes to the change, and Go Back returns.
    move_to(&harness, 20, cx);
    open(&harness, FILE, cx);
    assert_eq!(line(&harness, cx), CHANGED);
    cx.dispatch_action(harness.window, GoBack);
    cx.run_until_parked();
    assert_eq!(line(&harness, cx), 20);

    // A caret on a change stays there.
    let second = u32::try_from(CHANGED + 100).unwrap_or(0);
    move_to(&harness, second, cx);
    open(&harness, FILE, cx);
    assert_eq!(line(&harness, cx), CHANGED + 100);

    // An unchanged file opens as before.
    open(&harness, "src/main.rs", cx);
    assert_eq!(line(&harness, cx), 0);
}
