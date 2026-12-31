use std::error::Error;
use std::time::{Duration, Instant};

use super::{run_probe_command, run_probe_with_timeout};
use crate::cli_manager::probe_cursor_models;
use crate::test_support::write_script;

/// A probe that blocks on a full pipe fails with "Timed out" after this; long enough that a busy
/// machine never reaches it.
const BLOCKED_AFTER: Duration = Duration::from_secs(30);

/// Prints 8000 model lines (about 220 KiB), far more than a pipe buffer holds.
const BIG_MODEL_LIST: &str = "#!/bin/sh\n\
    echo 'Available models'\n\
    awk 'BEGIN { for (i = 0; i < 8000; i++) printf \"model-%05d - Model number %05d\\n\", i, i }'\n";

#[test]
fn probe_with_more_output_than_the_pipe_holds_returns_all_of_it() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("agent");
    write_script(&binary, BIG_MODEL_LIST)?;

    let output = run_probe_with_timeout(&binary, &["models"], &[], None, BLOCKED_AFTER)?;

    assert!(output.len() > 200 * 1024, "only {} bytes", output.len());
    assert_eq!(output.lines().count(), 8001);
    assert_eq!(
        output.lines().last(),
        Some("model-07999 - Model number 07999")
    );
    Ok(())
}

#[test]
fn cursor_models_probe_parses_a_long_model_list() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("agent");
    write_script(&binary, BIG_MODEL_LIST)?;

    let models = probe_cursor_models(&binary, None);

    assert_eq!(models.len(), 8000);
    assert_eq!(models.last().map(|m| m.id.as_str()), Some("model-07999"));
    Ok(())
}

#[test]
fn failing_probe_with_a_long_stack_trace_reports_its_first_line() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("agent");
    write_script(
        &binary,
        "#!/bin/sh\n\
         echo 'Error: not logged in' >&2\n\
         awk 'BEGIN { for (i = 0; i < 8000; i++) printf \"    at frame %05d (index.js:1:1)\\n\", i }' >&2\n\
         awk 'BEGIN { for (i = 0; i < 8000; i++) printf \"banner line %05d\\n\", i }'\n\
         exit 3\n",
    )?;

    let result = run_probe_with_timeout(&binary, &["status"], &[], Some(1), BLOCKED_AFTER);

    assert_eq!(result, Err(String::from("Error: not logged in")));
    Ok(())
}

#[test]
fn probe_that_never_exits_still_times_out() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("agent");
    write_script(&binary, "#!/bin/sh\necho starting\nexec sleep 60\n")?;

    let started = Instant::now();
    let result = run_probe_with_timeout(&binary, &[], &[], None, Duration::from_millis(300));

    assert_eq!(result, Err(String::from("Timed out")));
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "probe took {:?}",
        started.elapsed()
    );
    Ok(())
}

#[test]
fn background_child_holding_the_pipe_does_not_hang_the_probe() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("agent");
    // The background `sleep` inherits stdout and keeps it open after the probe itself exited.
    write_script(
        &binary,
        "#!/bin/sh\necho 'agent 1.2.3'\nsleep 60 &\nexit 0\n",
    )?;

    let started = Instant::now();
    let output = run_probe_command(&binary, &["--version"], &[])?;

    assert_eq!(output.trim(), "agent 1.2.3");
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "probe took {:?}",
        started.elapsed()
    );
    Ok(())
}

#[test]
fn cursor_without_a_model_list_has_no_models() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("agent");
    // A failed command may still print something that looks like a list.
    write_script(
        &binary,
        "#!/bin/sh\necho 'Available models'\necho 'gpt-5 - GPT-5'\nexit 1\n",
    )?;

    assert_eq!(probe_cursor_models(&binary, None), []);
    Ok(())
}
