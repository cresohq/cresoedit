use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use creso_core::search_path::enriched_dirs_from;

use super::{
    FOREIGN_GROK_DETAIL, executable_name, executable_name_for, foreign_path_detail,
    foreign_version_detail, search_dirs,
};
use crate::ProviderId;

fn touch(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, "")
}

#[test]
fn rejects_community_grok_and_grok_build_agent_links_by_path() {
    let community = Path::new("/usr/local/lib/node_modules/@vibe-kit/grok-cli/dist/index.js");
    assert_eq!(
        foreign_path_detail(ProviderId::Grok, community),
        Some(FOREIGN_GROK_DETAIL)
    );
    let official = Path::new("/Users/test/.grok/downloads/grok-1.0.104-darwin-arm64");
    assert_eq!(foreign_path_detail(ProviderId::Grok, official), None);
    assert!(foreign_path_detail(ProviderId::Cursor, official).is_some());
    assert_eq!(
        foreign_path_detail(
            ProviderId::Cursor,
            Path::new("/Users/test/.local/bin/agent")
        ),
        None
    );
}

#[test]
fn rejects_community_grok_by_version_output() {
    assert_eq!(
        foreign_version_detail(ProviderId::Grok, "@vibe-kit/grok-cli 0.0.34"),
        Some(FOREIGN_GROK_DETAIL)
    );
    assert_eq!(
        foreign_version_detail(ProviderId::Grok, "grok 1.0.104"),
        None
    );
    assert_eq!(
        foreign_version_detail(ProviderId::Copilot, "superagent 1.0"),
        None
    );
}

#[test]
fn search_skips_foreign_binaries_and_keeps_looking() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let community_dir = temp.path().join("node_modules/@vibe-kit/grok-cli/bin");
    let official_dir = temp.path().join(".local/bin");
    let grok = executable_name("grok");
    touch(&community_dir.join(grok.as_ref()))?;
    touch(&official_dir.join(grok.as_ref()))?;
    let exists = |path: &Path| path.is_file();

    let search = search_dirs(
        ProviderId::Grok,
        [community_dir.clone(), official_dir.clone()],
        exists,
    );
    assert_eq!(search.path, Some(official_dir.join(grok.as_ref())));
    assert_eq!(search.skipped, Some(FOREIGN_GROK_DETAIL));

    let only_community = search_dirs(ProviderId::Grok, [community_dir], exists);
    assert_eq!(only_community.path, None);
    assert_eq!(only_community.skipped, Some(FOREIGN_GROK_DETAIL));
    Ok(())
}

#[test]
fn cursor_search_ignores_the_agent_link_from_grok_build() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let grok_bin = temp.path().join(".grok/bin");
    let cursor_bin = temp.path().join(".local/bin");
    touch(&grok_bin.join(executable_name("agent").as_ref()))?;
    let exists = |path: &Path| path.is_file();

    let search = search_dirs(ProviderId::Cursor, [grok_bin.clone()], exists);
    assert_eq!(search.path, None);
    assert!(search.skipped.is_some());

    let cursor_agent = executable_name("cursor-agent");
    touch(&cursor_bin.join(cursor_agent.as_ref()))?;
    let dirs: [PathBuf; 2] = [grok_bin, cursor_bin.clone()];
    let search = search_dirs(ProviderId::Cursor, dirs, exists);
    assert_eq!(search.path, Some(cursor_bin.join(cursor_agent.as_ref())));
    Ok(())
}

#[test]
fn the_cli_on_the_users_path_wins_over_an_install_folder_copy() -> Result<(), Box<dyn Error>> {
    // Regression: the install folders used to come before the inherited `PATH`, so an outdated
    // `/usr/local/bin/codex` beat the one the user's shims select.
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("home");
    let user_shims = temp.path().join("shims");
    let install_dir = home.join(".local/bin");
    let Some(name) = ProviderId::Codex.binary_names().first() else {
        return Err("Codex has no binary name".into());
    };
    let name = if cfg!(windows) { "codex.exe" } else { *name };
    touch(&user_shims.join(name))?;
    touch(&install_dir.join(name))?;

    let process_path = env::join_paths([&user_shims])?;
    let in_temp = |dir: &Path| dir.starts_with(temp.path()) && dir.is_dir();
    let dirs = enriched_dirs_from(Some(&process_path), Some(&home), in_temp);
    assert_eq!(dirs, [user_shims.clone(), install_dir]);

    let search = search_dirs(ProviderId::Codex, &dirs, |path: &Path| path.is_file());
    assert_eq!(search.path, Some(user_shims.join(name)));
    Ok(())
}

#[test]
fn windows_looks_only_for_exe_files() -> std::io::Result<()> {
    assert_eq!(
        executable_name_for("claude-agent-acp", false),
        "claude-agent-acp"
    );
    assert_eq!(
        executable_name_for("claude-agent-acp", true),
        "claude-agent-acp.exe"
    );

    // npm puts a shell script without extension next to its `.cmd` shim; neither can be started.
    let temp = tempfile::tempdir()?;
    let npm = temp.path().join("npm");
    let standalone = temp.path().join("claude-agent-acp");
    touch(&npm.join("claude-agent-acp"))?;
    touch(&npm.join("claude-agent-acp.cmd"))?;
    let exe = executable_name("claude-agent-acp");
    touch(&standalone.join(exe.as_ref()))?;
    let search = search_dirs(ProviderId::Claude, [&npm, &standalone], |path: &Path| {
        path.is_file()
    });
    let expected = if cfg!(windows) { &standalone } else { &npm };
    assert_eq!(search.path, Some(expected.join(exe.as_ref())));
    Ok(())
}
