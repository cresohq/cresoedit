//! Files of an SSH project have `ssh://` paths that no local file check may answer. There is no
//! host here, so an action that asks the host ends with the error that it is not connected.
//!
//! These check behavior, not render counts, so they have no baseline entry.

use std::path::PathBuf;

use creso_core::{Document, DocumentId, DropZone};
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::workspace::projectless_probe::hooks;

const REMOTE_FILE: &str = "ssh://devbox/srv/app/main.rs";

fn asked_the_host(harness: &Harness, cx: &TestAppContext) -> bool {
    cx.run_until_parked();
    harness
        .read_workspace(cx, |ws, _| hooks::status_message(ws))
        .is_some_and(|message| message.contains("main.rs") && message.contains("devbox"))
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn reopening_a_closed_remote_tab_asks_the_host(cx: &TestAppContext) {
    let harness = Harness::boot("reopen_remote_tab", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        let closed = Document::new_at_path(DocumentId::new(900), PathBuf::from(REMOTE_FILE));
        ws.tabs.record_closed_tab(&closed, None);
        ws.reopen_closed_tab(window, cx);
    });
    assert!(asked_the_host(&harness, cx));
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn dropping_a_remote_file_on_the_editor_asks_the_host(cx: &TestAppContext) {
    let harness = Harness::boot("drop_remote_file", OpenFile::Main, cx);
    harness.update_workspace(cx, |ws, window, cx| {
        let pane = ws.layout.focused_pane();
        let paths = vec![PathBuf::from(REMOTE_FILE)];
        ws.handle_sidebar_files_drop(pane, DropZone::Center, paths, window, cx);
    });
    assert!(asked_the_host(&harness, cx));
}
