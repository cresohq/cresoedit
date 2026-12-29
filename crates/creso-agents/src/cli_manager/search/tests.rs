use std::collections::BTreeMap;
use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use super::DISABLE_CLI_SEARCH_ENV;
use crate::cli_manager::{
    detect_clis, find_standalone_claude_cli, find_standalone_pi_cli, resolve_binary,
};
use crate::{ALL_PROVIDERS, ProviderId};

const CHILD_TEST: &str =
    "cli_manager::search::tests::the_switch_hides_every_installed_cli_but_not_a_custom_path";
/// Set in the child process: the stub outside the search path.
const CUSTOM_STUB_VAR: &str = "CRESO_TEST_CUSTOM_STUB";

/// Writes a CLI that records its call in `calls`.
fn write_stub(path: &Path, calls: &Path) -> std::io::Result<()> {
    let script = format!(
        "#!/bin/sh\necho called >>'{}'\necho 1.0.0\n",
        calls.display()
    );
    fs::write(path, script)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

/// Checks in child processes, because a test must not change the environment it shares with others.
#[test]
fn the_switch_hides_every_installed_cli_but_not_a_custom_path() -> Result<(), Box<dyn Error>> {
    if let Some(custom) = env::var_os(CUSTOM_STUB_VAR).map(PathBuf::from) {
        check_in_child(&custom);
        return Ok(());
    }
    let temp = tempfile::tempdir()?;
    let bin = temp.path().join("bin");
    fs::create_dir(&bin)?;
    let calls = temp.path().join("calls");
    for name in ALL_PROVIDERS
        .iter()
        .flat_map(|provider| provider.binary_names())
        .chain(&["claude", "pi"])
    {
        write_stub(&bin.join(name), &calls)?;
    }
    let custom = temp.path().join("custom-cursor");
    write_stub(&custom, &calls)?;

    for switch in ["0", "1"] {
        let child = Command::new(env::current_exe()?)
            .env("PATH", &bin)
            .env("HOME", temp.path())
            .env(ProviderId::Codex.env_override_var(), bin.join("codex"))
            .env(CUSTOM_STUB_VAR, &custom)
            .env(DISABLE_CLI_SEARCH_ENV, switch)
            .args([CHILD_TEST, "--exact", "--nocapture"])
            .output()?;
        assert!(child.status.success(), "switch {switch}: {child:?}");
        assert!(!calls.exists(), "switch {switch} started a CLI");
    }
    Ok(())
}

fn check_in_child(custom: &Path) {
    let hidden = super::cli_search_disabled();
    assert_eq!(find_standalone_claude_cli().is_none(), hidden);
    assert_eq!(find_standalone_pi_cli().is_none(), hidden);
    for provider in ALL_PROVIDERS {
        assert_eq!(
            resolve_binary(provider, None).is_none(),
            hidden,
            "{provider:?}"
        );
    }
    assert_eq!(
        resolve_binary(ProviderId::Cursor, Some(custom)).as_deref(),
        Some(custom)
    );
    if hidden {
        let statuses = detect_clis(&ALL_PROVIDERS, &BTreeMap::new());
        assert_eq!(statuses.len(), ALL_PROVIDERS.len());
        for status in statuses {
            assert!(!status.is_installed(), "{status:?}");
        }
    }
}
