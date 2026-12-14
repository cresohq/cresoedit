use std::error::Error;

use super::{is_workspace_trust_error, trust_workspace};
use crate::AgentError;

#[test]
fn recognizes_the_cursor_trust_refusal() {
    let message = "Failed to create ACP session: protocol error: [-32600] Invalid request: \
                   Workspace Trust Required: /p is not trusted.";
    assert!(is_workspace_trust_error(message));
    assert!(!is_workspace_trust_error(
        "Failed to create ACP session: timed out"
    ));
}

#[test]
fn starts_the_cli_in_the_project_with_trust_flag() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let project = dir.path().join("project");
    std::fs::create_dir(&project)?;
    let cli = dir.path().join("agent");
    crate::test_support::write_script(
        &cli,
        "#!/bin/sh\n[ \"$1 $2\" = \"--trust acp\" ] && pwd > trusted\n",
    )?;
    trust_workspace(&cli, &project)?;
    let recorded = std::fs::read_to_string(project.join("trusted"))?;
    assert_eq!(recorded.trim(), project.canonicalize()?.to_string_lossy());
    Ok(())
}

#[test]
fn reports_a_failing_cli() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let cli = dir.path().join("agent");
    crate::test_support::write_script(&cli, "#!/bin/sh\nexit 3\n")?;
    assert!(matches!(
        trust_workspace(&cli, dir.path()),
        Err(AgentError::ProcessExited(_))
    ));
    Ok(())
}
