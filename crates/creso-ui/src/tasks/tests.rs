use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use creso_projects::ProjectTask;
use creso_projects::tasks::{TaskSaveOutcome, load_tasks, save_tasks, tasks_file_path};

use super::picker_view::picker_list_message;
use super::state::{ReplaceResult, TaskEffect, TasksLoad, TasksState};

fn task(name: &str, command: &str) -> ProjectTask {
    ProjectTask {
        name: name.to_owned(),
        command: command.to_owned(),
        cwd: None,
        env: BTreeMap::new(),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "test setup writes an invalid tasks file"
)]
fn write_broken_tasks_file(root: &Path) -> Result<(), Box<dyn Error>> {
    std::fs::write(tasks_file_path(root), "[[task]]\nname = \"broken\"\n")?;
    Ok(())
}

fn load_into_state(state: &mut TasksState, root: &Path) -> Result<(), Box<dyn Error>> {
    let Some(TaskEffect::Reload {
        root: reload_root,
        load_generation,
    }) = state.reload(Some(root.to_path_buf()))
    else {
        return Err("expected immediate reload effect".into());
    };
    let result = load_tasks(&reload_root).map_err(|err| err.to_string());
    let (changed, next) = state.finish_reload(&reload_root, load_generation, result);
    assert!(changed);
    assert!(next.is_none());
    Ok(())
}

#[test]
fn same_root_pending_reload_blocks_running_stale_tasks() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    save_tasks(
        root,
        &[task("Test", "cargo test"), task("Build", "cargo build")],
    )?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root)?;
    assert!(state.is_loaded());
    assert_eq!(state.visible_indices(""), vec![0, 1]);
    let initial_run = state.resolve_run("", 0).ok_or("expected runnable task")?;
    assert_eq!(initial_run.spec.command, "cargo test");
    assert_eq!(
        picker_list_message(
            state.root(),
            state.load_state(),
            state.tasks().len(),
            state.visible_indices("").len(),
        ),
        None
    );

    // Update disk, then start a same-root reload without completing it yet.
    save_tasks(root, &[task("Test", "cargo test --workspace")])?;
    let Some(TaskEffect::Reload {
        root: reload_root,
        load_generation,
    }) = state.reload(Some(root.to_path_buf()))
    else {
        return Err("expected reload effect".into());
    };

    // While loading, stale commands must neither be listed nor runnable (Enter or click).
    assert_eq!(state.load_state(), &TasksLoad::Loading);
    assert!(!state.is_loaded());
    assert!(!state.is_editable());
    assert_eq!(state.tasks().len(), 0);
    assert_eq!(state.visible_indices(""), Vec::<usize>::new());
    assert!(state.resolve_run("", 0).is_none());
    assert!(state.resolve_run("test", 0).is_none());
    assert_eq!(
        picker_list_message(
            state.root(),
            state.load_state(),
            state.tasks().len(),
            state.visible_indices("").len(),
        ),
        Some("Loading tasks…".to_owned())
    );

    // Once the reload finishes, the updated command becomes runnable.
    let result = load_tasks(&reload_root).map_err(|err| err.to_string());
    let (changed, next) = state.finish_reload(&reload_root, load_generation, result);
    assert!(changed);
    assert!(next.is_none());
    assert!(state.is_loaded());
    let fresh_run = state.resolve_run("", 0).ok_or("expected refreshed task")?;
    assert_eq!(fresh_run.spec.command, "cargo test --workspace");
    Ok(())
}

#[test]
fn same_root_failed_reload_blocks_running_stale_tasks() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    save_tasks(root, &[task("Test", "cargo test")])?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root)?;
    assert!(state.resolve_run("", 0).is_some());

    // Break the tasks file and reopen the picker on the same project root.
    write_broken_tasks_file(root)?;
    let Some(TaskEffect::Reload {
        root: reload_root,
        load_generation,
    }) = state.reload(Some(root.to_path_buf()))
    else {
        return Err("expected reload effect".into());
    };
    let result = load_tasks(&reload_root).map_err(|err| err.to_string());
    assert!(result.is_err());
    let (changed, next) = state.finish_reload(&reload_root, load_generation, result);
    assert!(changed);
    assert!(next.is_none());

    // Failed reload must not leave old same-root tasks visible, runnable, or editable.
    assert!(matches!(state.load_state(), TasksLoad::Failed(_)));
    assert!(!state.is_loaded());
    assert!(!state.is_editable());
    assert_eq!(state.tasks().len(), 0);
    assert_eq!(state.visible_indices(""), Vec::<usize>::new());
    assert!(state.resolve_run("", 0).is_none());
    assert!(matches!(
        state.replace(vec![task("Other", "echo hi")]),
        ReplaceResult::Ignored
    ));
    let message = picker_list_message(
        state.root(),
        state.load_state(),
        state.tasks().len(),
        state.visible_indices("").len(),
    )
    .ok_or("expected failure message")?;
    assert!(
        message.starts_with("Could not read the tasks file:"),
        "{message}"
    );
    Ok(())
}

#[test]
fn idle_and_closed_project_cannot_run_tasks() {
    let mut state = TasksState::default();
    assert!(!state.is_loaded());
    assert!(state.resolve_run("", 0).is_none());
    assert_eq!(
        picker_list_message(state.root(), state.load_state(), 0, 0),
        Some("Open a project folder to save and run tasks.".to_owned())
    );

    assert!(state.reload(None).is_none());
    assert_eq!(state.load_state(), &TasksLoad::Idle);
    assert!(state.resolve_run("", 0).is_none());
}

#[test]
fn overlapping_saves_serialize_and_survive_delayed_first_write_and_restart()
-> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let initial = vec![task("A", "echo a"), task("B", "echo b")];
    let edited = vec![task("A", "echo a"), task("B", "echo b2")];
    let deleted = vec![task("A", "echo a")];
    save_tasks(root, &initial)?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root)?;

    // Save 1 starts in flight and is delayed before writing to disk.
    let ReplaceResult::Applied(Some(TaskEffect::Save {
        root: root_1,
        save_generation: gen_1,
        ticket: ticket_1,
        tasks: tasks_1,
    })) = state.replace(edited)
    else {
        return Err("expected first save effect".into());
    };

    // Edit 2 deletes task B while Save 1 is still in flight; it must queue instead of racing.
    let ReplaceResult::Applied(queued) = state.replace(deleted.clone()) else {
        return Err("expected second replace to apply".into());
    };
    assert!(queued.is_none());
    assert_eq!(state.tasks(), deleted.as_slice());

    // Save 1 finally runs (superseded by Save 2's ticket) and reports completion, draining Save 2.
    assert_eq!(ticket_1.save(&tasks_1)?, TaskSaveOutcome::Superseded);
    let (changed_1, next_1) = state.finish_save(&root_1, gen_1, Ok(()));
    assert!(!changed_1);
    let Some(TaskEffect::Save {
        root: root_2,
        save_generation: gen_2,
        ticket: ticket_2,
        tasks: tasks_2,
    }) = next_1
    else {
        return Err("expected queued second save".into());
    };
    assert_eq!(tasks_2, deleted);
    assert_eq!(ticket_2.save(&tasks_2)?, TaskSaveOutcome::Written);
    let (changed_2, next_2) = state.finish_save(&root_2, gen_2, Ok(()));
    assert!(!changed_2);
    assert!(next_2.is_none());

    // Simulate a fresh restart reading from disk: deleted task B does not return.
    let mut restarted = TasksState::default();
    load_into_state(&mut restarted, root)?;
    assert_eq!(restarted.tasks(), deleted.as_slice());
    Ok(())
}

#[test]
fn delayed_completion_after_first_write_still_applies_second_save() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let initial = vec![task("A", "echo a"), task("B", "echo b")];
    let edited = vec![task("A", "echo a"), task("B", "echo b2")];
    let deleted = vec![task("A", "echo a")];
    save_tasks(root, &initial)?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root)?;

    // Save 1 writes to disk before Edit 2 is submitted, but its UI completion arrives later.
    let ReplaceResult::Applied(Some(TaskEffect::Save {
        root: root_1,
        save_generation: gen_1,
        ticket: ticket_1,
        tasks: tasks_1,
    })) = state.replace(edited)
    else {
        return Err("expected first save effect".into());
    };
    assert_eq!(ticket_1.save(&tasks_1)?, TaskSaveOutcome::Written);

    // Edit 2 deletes task B before Save 1's completion message is processed.
    let ReplaceResult::Applied(queued) = state.replace(deleted.clone()) else {
        return Err("expected second replace to apply".into());
    };
    assert!(queued.is_none());

    // Save 1 completes and triggers Save 2, overwriting disk with the latest task list.
    let (_, next) = state.finish_save(&root_1, gen_1, Ok(()));
    let Some(TaskEffect::Save {
        root: root_2,
        save_generation: gen_2,
        ticket: ticket_2,
        tasks: tasks_2,
    }) = next
    else {
        return Err("expected second save to drain".into());
    };
    assert_eq!(ticket_2.save(&tasks_2)?, TaskSaveOutcome::Written);
    let (_, next_after_2) = state.finish_save(&root_2, gen_2, Ok(()));
    assert!(next_after_2.is_none());
    assert_eq!(load_tasks(root)?, deleted);
    Ok(())
}

#[test]
fn immediate_reopen_reload_waits_behind_pending_save() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let initial = vec![task("A", "echo a"), task("B", "echo b")];
    let deleted = vec![task("A", "echo a")];
    save_tasks(root, &initial)?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root)?;

    // Delete B; save is in flight and disk still holds [A, B].
    let ReplaceResult::Applied(Some(TaskEffect::Save {
        root: save_root,
        save_generation,
        ticket,
        tasks,
    })) = state.replace(deleted.clone())
    else {
        return Err("expected save effect".into());
    };
    assert_eq!(load_tasks(root)?, initial);

    // Immediately reopen the picker before the save completes: reload must wait behind the save
    // and must not allow running stale tasks while waiting.
    assert!(state.reload(Some(root.to_path_buf())).is_none());
    assert_eq!(state.load_state(), &TasksLoad::Loading);
    assert!(state.resolve_run("", 0).is_none());

    // Finish the save; the queued reload now runs against the updated file.
    assert_eq!(ticket.save(&tasks)?, TaskSaveOutcome::Written);
    let (_, next) = state.finish_save(&save_root, save_generation, Ok(()));
    let Some(TaskEffect::Reload {
        root: reload_root,
        load_generation,
    }) = next
    else {
        return Err("expected reload queued behind save".into());
    };
    let loaded = load_tasks(&reload_root).map_err(|err| err.to_string());
    let (changed, after_reload) = state.finish_reload(&reload_root, load_generation, loaded);
    assert!(changed);
    assert!(after_reload.is_none());
    assert_eq!(state.load_state(), &TasksLoad::Loaded);
    assert_eq!(state.tasks(), deleted.as_slice());
    Ok(())
}

#[test]
fn coalesced_saves_drain_latest_edit_before_queued_reload() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let initial = vec![task("A", "echo a"), task("B", "echo b")];
    let intermediate = vec![task("A", "echo a")];
    let final_tasks = vec![task("A", "echo a"), task("C", "echo c")];
    save_tasks(root, &initial)?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root)?;

    let ReplaceResult::Applied(Some(TaskEffect::Save {
        root: root_1,
        save_generation: gen_1,
        ticket: ticket_1,
        tasks: tasks_1,
    })) = state.replace(initial)
    else {
        return Err("expected first save".into());
    };
    assert!(matches!(
        state.replace(intermediate),
        ReplaceResult::Applied(None)
    ));
    assert!(matches!(
        state.replace(final_tasks.clone()),
        ReplaceResult::Applied(None)
    ));
    assert!(state.reload(Some(root.to_path_buf())).is_none());

    // Save 1 finishes -> latest coalesced Save 3 runs BEFORE the queued reload.
    assert_eq!(ticket_1.save(&tasks_1)?, TaskSaveOutcome::Superseded);
    let (_, next_1) = state.finish_save(&root_1, gen_1, Ok(()));
    let Some(TaskEffect::Save {
        root: root_3,
        save_generation: gen_3,
        ticket: ticket_3,
        tasks: tasks_3,
    }) = next_1
    else {
        return Err("expected latest coalesced save before reload".into());
    };
    assert_eq!(tasks_3, final_tasks);
    assert_eq!(ticket_3.save(&tasks_3)?, TaskSaveOutcome::Written);

    // Save 3 finishes -> queued reload runs and reads [A, C].
    let (_, next_2) = state.finish_save(&root_3, gen_3, Ok(()));
    let Some(TaskEffect::Reload {
        root: reload_root,
        load_generation,
    }) = next_2
    else {
        return Err("expected reload after coalesced save".into());
    };
    let loaded = load_tasks(&reload_root).map_err(|err| err.to_string());
    let (changed, next_3) = state.finish_reload(&reload_root, load_generation, loaded);
    assert!(changed);
    assert!(next_3.is_none());
    assert_eq!(state.tasks(), final_tasks.as_slice());
    Ok(())
}

#[test]
fn failed_save_error_survives_immediate_same_root_reload_and_clears_on_switch()
-> Result<(), Box<dyn Error>> {
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let root_a = dir_a.path();
    let root_b = dir_b.path();
    let initial = vec![task("A", "echo a")];
    save_tasks(root_a, &initial)?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root_a)?;

    let ReplaceResult::Applied(Some(TaskEffect::Save {
        root: save_root,
        save_generation,
        ..
    })) = state.replace(Vec::new())
    else {
        return Err("expected save effect".into());
    };
    assert!(state.reload(Some(root_a.to_path_buf())).is_none());

    // Save fails after an immediate same-root reload was queued: error is still reported and
    // the queued reload still runs to show the truthful on-disk list.
    let (changed, next) = state.finish_save(&save_root, save_generation, Err("disk full".into()));
    assert!(changed);
    assert_eq!(state.save_error(), Some("Could not save tasks: disk full"));
    let Some(TaskEffect::Reload {
        root: reload_root,
        load_generation,
    }) = next
    else {
        return Err("expected reload after failed save".into());
    };
    let loaded = load_tasks(&reload_root).map_err(|err| err.to_string());
    let (_, after_reload) = state.finish_reload(&reload_root, load_generation, loaded);
    assert!(after_reload.is_none());
    assert_eq!(state.tasks(), initial.as_slice());
    assert_eq!(state.save_error(), Some("Could not save tasks: disk full"));

    // Switching projects clears the previous project's save error.
    let _ = state.reload(Some(root_b.to_path_buf()));
    assert_eq!(state.save_error(), None);
    Ok(())
}

#[test]
fn switching_projects_and_returning_orders_reload_behind_pending_save() -> Result<(), Box<dyn Error>>
{
    let dir_a = tempfile::tempdir()?;
    let dir_b = tempfile::tempdir()?;
    let root_a = dir_a.path();
    let root_b = dir_b.path();
    let initial_a = vec![task("A", "echo a"), task("B", "echo b")];
    let deleted_a = vec![task("A", "echo a")];
    save_tasks(root_a, &initial_a)?;
    save_tasks(root_b, &[task("Other", "echo other")])?;

    let mut state = TasksState::default();
    load_into_state(&mut state, root_a)?;

    let ReplaceResult::Applied(Some(TaskEffect::Save {
        root: save_root_a,
        save_generation: save_gen_a,
        ticket: ticket_a,
        tasks: tasks_a,
    })) = state.replace(deleted_a.clone())
    else {
        return Err("expected save for root_a".into());
    };

    // Switch to root_b (runs independently), then switch back to root_a before root_a's save ends.
    let Some(TaskEffect::Reload {
        root: reload_root_b,
        load_generation: load_gen_b,
    }) = state.reload(Some(root_b.to_path_buf()))
    else {
        return Err("expected independent reload for root_b".into());
    };
    assert!(state.reload(Some(root_a.to_path_buf())).is_none());
    assert_eq!(state.load_state(), &TasksLoad::Loading);

    // Late reload completion for root_b is ignored.
    let loaded_b = load_tasks(&reload_root_b).map_err(|err| err.to_string());
    let (changed_b, next_b) = state.finish_reload(&reload_root_b, load_gen_b, loaded_b);
    assert!(!changed_b);
    assert!(next_b.is_none());
    assert_eq!(state.load_state(), &TasksLoad::Loading);

    // Save for root_a completes and triggers the queued reload for root_a.
    assert_eq!(ticket_a.save(&tasks_a)?, TaskSaveOutcome::Written);
    let (_, next_a) = state.finish_save(&save_root_a, save_gen_a, Ok(()));
    let Some(TaskEffect::Reload {
        root: reload_root_a,
        load_generation: load_gen_a,
    }) = next_a
    else {
        return Err("expected queued reload for root_a".into());
    };
    let loaded_a = load_tasks(&reload_root_a).map_err(|err| err.to_string());
    let (changed_a, after_a) = state.finish_reload(&reload_root_a, load_gen_a, loaded_a);
    assert!(changed_a);
    assert!(after_a.is_none());
    assert_eq!(state.tasks(), deleted_a.as_slice());
    Ok(())
}
