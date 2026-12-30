use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

use super::{HEADER, MAX_BYTES, add_to, read};
use crate::{ApprovalMode, ProviderId, SessionAccess, SessionLaunchSpec};

fn spec(own: Option<&str>) -> SessionLaunchSpec {
    SessionLaunchSpec {
        provider: ProviderId::Claude,
        binary: PathBuf::from("claude"),
        profile: None,
        cwd: PathBuf::from("/tmp"),
        resume_remote_id: None,
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: SessionAccess::Interactive,
        extra_env: Vec::new(),
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: own.map(str::to_owned),
        prompt_suggestions: false,
    }
}

#[test]
fn a_missing_or_blank_file_changes_nothing() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("AGENTS.md");
    let mut launch = spec(Some("Delegate."));
    add_to(&mut launch, &path);
    assert_eq!(launch.system_instructions.as_deref(), Some("Delegate."));

    fs::write(&path, "\u{feff} \n\n")?;
    let mut launch = spec(None);
    add_to(&mut launch, &path);
    assert_eq!(launch.system_instructions, None);
    Ok(())
}

#[test]
fn the_text_comes_before_the_sessions_own_instructions() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("AGENTS.md");
    fs::write(&path, "Answer in German.\n")?;

    let mut launch = spec(None);
    add_to(&mut launch, &path);
    assert_eq!(
        launch.system_instructions,
        Some(format!("{HEADER}\n\nAnswer in German."))
    );
    let mut launch = spec(Some("Delegate."));
    add_to(&mut launch, &path);
    assert_eq!(
        launch.system_instructions,
        Some(format!("{HEADER}\n\nAnswer in German.\n\nDelegate."))
    );
    Ok(())
}

#[test]
fn oneshot_turns_do_not_get_the_text() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("AGENTS.md");
    fs::write(&path, "Answer in German.")?;
    let mut launch = spec(None);
    launch.oneshot_text = true;
    add_to(&mut launch, &path);
    assert_eq!(launch.system_instructions, None);
    Ok(())
}

#[test]
fn a_long_file_is_cut_between_characters() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("AGENTS.md");
    // The limit falls into the middle of an "ä".
    fs::write(&path, format!("a{}", "ä".repeat(MAX_BYTES)))?;
    let text = read(&path)?.ok_or("no text")?;
    assert_eq!(text.len(), MAX_BYTES - 1);
    assert!(text.ends_with('ä'));
    Ok(())
}
