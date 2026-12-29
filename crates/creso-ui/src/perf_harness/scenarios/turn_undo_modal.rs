//! End-to-end GPUI scenario for the turn-undo conflict modal (#508):
//! opening Local History for a conflicted file, returning via dismiss/Esc and after restore,
//! handling a file without history while keeping the modal open, applying clean files, and
//! handling late conflicts.
//!
//! Checks state and rendering, not render counts, so it has no baseline entry.
#![expect(
    clippy::panic,
    reason = "test scenario: a broken fixture must fail the scenario"
)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use creso_chats_client::copy::ChatKey;
use creso_history::{HistoryStore, TurnRef};
use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};
use crate::local_history::{LocalHistory, TurnUndoModal, confirm_turn_undo_modal};
use crate::modals::ActiveModal;

#[expect(
    clippy::disallowed_methods,
    reason = "test setup writes files in the sandbox project"
)]
fn write_file(path: &Path, text: &str) {
    let written = std::fs::write(path, text);
    assert!(written.is_ok(), "{}: {written:?}", path.display());
}

#[expect(
    clippy::disallowed_methods,
    reason = "test reads file back from sandbox project"
)]
fn read_file(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn seed_turn_with_conflicts(
    store: &Arc<HistoryStore>,
    root: &Path,
    turn: &TurnRef,
) -> (PathBuf, PathBuf, PathBuf) {
    let clean = root.join("clean.txt");
    let conflict_a = root.join("conflict_a.txt");
    let conflict_b = root.join("conflict_b.txt");
    write_file(&clean, "line1\nline2\n");
    write_file(&conflict_a, "a\nb\nc\n");
    write_file(&conflict_b, "x\ny\nz\n");

    let started = store.start_session();
    assert!(started.is_ok(), "start_session failed: {started:?}");

    // Record the pre-turn baseline explicitly because `Harness::boot` already started the
    // project's history store before these files were created.
    let t0 = SystemTime::now();
    let baseline = store.record_changes(&[
        (clean.clone(), t0),
        (conflict_a.clone(), t0),
        (conflict_b.clone(), t0),
    ]);
    assert!(
        baseline.is_ok(),
        "baseline record_changes failed: {baseline:?}"
    );

    let t1 = t0 + Duration::from_secs(60);
    let claimed = store.record_claim(
        turn,
        "Claude · Refactor",
        t1,
        t1,
        &[clean.clone(), conflict_a.clone(), conflict_b.clone()],
    );
    assert!(claimed.is_ok(), "record_claim failed: {claimed:?}");

    write_file(&clean, "line1\nagent edit\n");
    write_file(&conflict_a, "a\nagent A\nc\n");
    write_file(&conflict_b, "x\nagent B\nz\n");
    let t_edit = t1 + Duration::from_millis(100);
    let rec1 = store.record_changes(&[
        (clean.clone(), t_edit),
        (conflict_a.clone(), t_edit),
        (conflict_b.clone(), t_edit),
    ]);
    assert!(rec1.is_ok(), "record_changes 1 failed: {rec1:?}");

    // Overlapping user edits on conflict_a and conflict_b.
    let t2 = t1 + Duration::from_secs(60);
    write_file(&conflict_a, "a\nuser A\nc\n");
    write_file(&conflict_b, "x\nuser B\nz\n");
    let rec2 = store.record_changes(&[(conflict_a.clone(), t2), (conflict_b.clone(), t2)]);
    assert!(rec2.is_ok(), "record_changes 2 failed: {rec2:?}");

    (clean, conflict_a, conflict_b)
}

fn open_turn_undo_preview(
    harness: &Harness,
    turn: &TurnRef,
    cx: &TestAppContext,
) -> (PathBuf, PathBuf, PathBuf) {
    let root = harness
        .read_workspace(cx, |ws, _| {
            ws.explorer.tree.as_ref().map(|t| t.root_path.clone())
        })
        .unwrap_or_else(|| panic!("expected booted workspace to have an open project"));

    let store = cx.update(|cx| LocalHistory::store(&root, cx));
    let paths = seed_turn_with_conflicts(&store, &root, turn);
    let plan = store
        .plan_turn_revert(turn, &BTreeSet::new())
        .unwrap_or_else(|err| panic!("plan_turn_revert failed: {err}"));
    assert_eq!(plan.file_count(), 1);
    assert_eq!(plan.conflicts().len(), 2);

    harness.update_workspace(cx, |ws, window, cx| {
        let focus = cx.focus_handle();
        let modal =
            TurnUndoModal::preview(ChatKey::PREVIEW, plan, Arc::clone(&store), focus.clone());
        ws.present_modal(
            ActiveModal::TurnUndo(Box::new(modal)),
            Some(focus),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    paths
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn turn_undo_conflict_modal_round_trip(cx: &TestAppContext) {
    let harness = Harness::boot("turn_undo_conflict_modal_round_trip", OpenFile::Main, cx);
    let turn = TurnRef {
        chat_id: String::from("chat-508"),
        prompt_id: 1,
    };
    let (clean, conflict_a, conflict_b) = open_turn_undo_preview(&harness, &turn, cx);

    // 2. Open Local History for conflict_a.txt -> transitions to LocalHistoryModal with return_to.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.show_local_history_for_turn_undo(PathBuf::from("conflict_a.txt"), window, cx);
    });
    cx.run_until_parked();

    let in_history = harness.read_workspace(cx, |ws, _| {
        matches!(
            &ws.modal.active,
            Some(ActiveModal::LocalHistory(modal)) if modal.has_return_target()
        )
    });
    assert!(
        in_history,
        "expected LocalHistoryModal with return target after clicking Open Local History"
    );

    // 3. Dismissing Local History (Back / Esc / backdrop) returns to TurnUndoModal without marking restored.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.dismiss_modal(window, cx);
    });
    cx.run_until_parked();

    let (back_in_undo, a_restored) = harness.read_workspace(cx, |ws, _| match &ws.modal.active {
        Some(ActiveModal::TurnUndo(modal)) => {
            (true, modal.is_restored(Path::new("conflict_a.txt")))
        }
        _ => (false, false),
    });
    assert!(back_in_undo, "expected dismiss to return to TurnUndoModal");
    assert!(
        !a_restored,
        "dismissing without restoring must not mark conflict_a.txt restored"
    );

    // 4. Open Local History for conflict_a.txt again and return after a restore -> marks restored.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.show_local_history_for_turn_undo(PathBuf::from("conflict_a.txt"), window, cx);
    });
    cx.run_until_parked();
    harness.update_workspace(cx, |ws, window, cx| {
        ws.close_local_history_modal(true, window, cx);
    });
    cx.run_until_parked();

    let (still_in_undo, a_restored, b_restored) =
        harness.read_workspace(cx, |ws, _| match &ws.modal.active {
            Some(ActiveModal::TurnUndo(modal)) => (
                true,
                modal.is_restored(Path::new("conflict_a.txt")),
                modal.is_restored(Path::new("conflict_b.txt")),
            ),
            _ => (false, false, false),
        });
    assert!(still_in_undo);
    assert!(a_restored, "conflict_a.txt should be marked Restored");
    assert!(!b_restored, "conflict_b.txt should remain unmarked");

    // 5. Opening Local History for a file with no versions keeps TurnUndoModal open with a notice.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.show_local_history_for_turn_undo(PathBuf::from("no_history.bin"), window, cx);
    });
    cx.run_until_parked();

    let (stayed_open, has_notice) = harness.read_workspace(cx, |ws, _| match &ws.modal.active {
        Some(ActiveModal::TurnUndo(modal)) => (true, modal.notice().is_some()),
        _ => (false, false),
    });
    assert!(
        stayed_open,
        "missing local history must keep TurnUndoModal open"
    );
    assert!(
        has_notice,
        "missing local history must show an inline notice inside TurnUndoModal"
    );

    // 6. Confirming Undo Changes restores clean.txt, leaves conflicts untouched, and closes modal.
    harness.update_workspace(cx, |ws, window, cx| {
        confirm_turn_undo_modal(ws, window, cx);
    });
    cx.run_until_parked();

    let closed = harness.read_workspace(cx, |ws, _| ws.modal.active.is_none());
    assert!(closed, "TurnUndoModal should close after clean apply");
    assert_eq!(read_file(&clean), "line1\nline2\n");
    assert_eq!(read_file(&conflict_a), "a\nuser A\nc\n");
    assert_eq!(read_file(&conflict_b), "x\nuser B\nz\n");
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn turn_undo_late_conflicts_opens_modal_and_returns(cx: &TestAppContext) {
    let harness = Harness::boot(
        "turn_undo_late_conflicts_opens_modal_and_returns",
        OpenFile::Main,
        cx,
    );
    let turn = TurnRef {
        chat_id: String::from("chat-508-late"),
        prompt_id: 2,
    };
    let (clean, _, _) = open_turn_undo_preview(&harness, &turn, cx);

    // Mutate clean.txt on disk between preview and confirm to trigger a late conflict.
    write_file(&clean, "line1\nchanged during preview\n");
    harness.update_workspace(cx, |ws, window, cx| {
        confirm_turn_undo_modal(ws, window, cx);
    });
    cx.run_until_parked();

    let (is_late_modal, has_apply, conflicts) =
        harness.read_workspace(cx, |ws, _| match &ws.modal.active {
            Some(ActiveModal::TurnUndo(modal)) => {
                (true, modal.has_apply_action(), modal.conflict_count())
            }
            _ => (false, true, 0),
        });
    assert!(is_late_modal, "late conflicts must present TurnUndoModal");
    assert!(!has_apply, "late conflicts modal must not offer apply");
    assert_eq!(conflicts, 1);

    // Clicking Open Local History on the late-conflicted file works and returns.
    harness.update_workspace(cx, |ws, window, cx| {
        ws.show_local_history_for_turn_undo(PathBuf::from("clean.txt"), window, cx);
    });
    cx.run_until_parked();
    assert!(harness.read_workspace(cx, |ws, _| {
        matches!(
            &ws.modal.active,
            Some(ActiveModal::LocalHistory(modal)) if modal.has_return_target()
        )
    }));

    harness.update_workspace(cx, |ws, window, cx| {
        ws.dismiss_modal(window, cx);
    });
    cx.run_until_parked();
    assert!(harness.read_workspace(cx, |ws, _| {
        matches!(&ws.modal.active, Some(ActiveModal::TurnUndo(_)))
    }));
}
