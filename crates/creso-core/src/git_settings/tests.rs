use super::{GitSettings, PostCommitCommand, ROOT_REPO_KEY, WorkspaceGitPanelState};

#[test]
fn defaults_match_vscode_cursor_conventions() {
    let settings = GitSettings::default();
    assert!(!settings.rebase_when_sync);
    assert!(!settings.auto_stash);
    assert!(!settings.pull_tags);
    assert!(settings.confirm_sync);
    assert!(!settings.enable_smart_commit);
    assert!(settings.suggest_smart_commit);
    assert_eq!(settings.post_commit_command, PostCommitCommand::None);
    assert!(settings.use_force_push_with_lease);
    assert!(settings.enable_status_bar_sync);
    assert!(settings.inline_blame);
}

#[test]
fn partial_toml_deserializes_with_defaults() -> Result<(), toml::de::Error> {
    let parsed: GitSettings = toml::from_str(
        r#"
            auto_stash = true
            confirm_sync = false
            post_commit_command = "sync"
            "#,
    )?;
    assert!(parsed.auto_stash);
    assert!(!parsed.confirm_sync);
    assert_eq!(parsed.post_commit_command, PostCommitCommand::Sync);
    assert!(!parsed.pull_tags);
    assert!(parsed.suggest_smart_commit);
    assert!(parsed.enable_status_bar_sync);
    assert!(parsed.inline_blame);
    Ok(())
}

#[test]
fn inline_blame_can_be_disabled_in_toml() -> Result<(), toml::de::Error> {
    let parsed: GitSettings = toml::from_str("inline_blame = false\n")?;
    assert!(!parsed.inline_blame);
    Ok(())
}

#[test]
fn workspace_git_panel_state_persists_collapse_flags_and_custom_order()
-> Result<(), Box<dyn std::error::Error>> {
    let mut state = WorkspaceGitPanelState::default();
    assert!(state.is_empty());

    state.set_repo_collapsed("packages/ui", true);
    state.set_stashes_collapsed(ROOT_REPO_KEY, true);
    state.set_submodules_collapsed(ROOT_REPO_KEY, true);
    assert!(!state.is_empty());
    assert!(state.is_repo_collapsed("packages/ui"));
    assert!(!state.is_repo_collapsed(ROOT_REPO_KEY));
    assert!(state.is_stashes_collapsed(ROOT_REPO_KEY));
    assert!(state.is_submodules_collapsed(ROOT_REPO_KEY));

    // Dragging `packages/ui` onto root moves it to index 0; hidden keys stay remembered.
    state.repo_order = vec![
        ROOT_REPO_KEY.to_owned(),
        String::from("packages/hidden"),
        String::from("packages/ui"),
    ];
    let visible = vec![
        ROOT_REPO_KEY.to_owned(),
        String::from("packages/ui"),
        String::from("packages/api"),
    ];
    assert!(state.move_repo_to_target(&visible, "packages/ui", ROOT_REPO_KEY));
    assert_eq!(
        state.repo_order,
        vec!["packages/ui", "", "packages/api", "packages/hidden"]
    );

    let mut items = vec!["", "packages/api", "packages/new", "packages/ui"];
    state.sort_by_order(&mut items, |item| item);
    assert_eq!(
        items,
        vec!["packages/ui", "", "packages/api", "packages/new"]
    );

    // Delta move shifts `packages/api` up by one slot.
    let visible_after = vec![
        String::from("packages/ui"),
        ROOT_REPO_KEY.to_owned(),
        String::from("packages/api"),
    ];
    assert!(state.move_repo_by_delta(&visible_after, "packages/api", -1));
    assert_eq!(
        state.repo_order,
        vec!["packages/ui", "packages/api", "", "packages/hidden"]
    );
    assert!(!state.move_repo_by_delta(&visible_after, "packages/ui", -1));

    // TOML roundtrip preserves everything cleanly.
    let encoded = toml::to_string(&state)?;
    let decoded: WorkspaceGitPanelState = toml::from_str(&encoded)?;
    assert_eq!(decoded, state);

    // Clearing flags removes them cleanly.
    state.set_repo_collapsed("packages/ui", false);
    assert!(!state.is_repo_collapsed("packages/ui"));
    Ok(())
}

#[test]
fn moving_a_repository_by_steps_stops_at_the_ends() {
    let visible = ["a", "b", "c"].map(String::from);
    for (key, delta, order) in [
        ("a", 1, Some(["b", "a", "c"])),
        ("c", -1, Some(["a", "c", "b"])),
        ("a", 2, Some(["b", "c", "a"])),
        ("a", -1, None),
        ("c", 1, None),
        ("b", 0, None),
        ("gone", 1, None),
    ] {
        let mut state = WorkspaceGitPanelState::default();
        let moved = state.move_repo_by_delta(&visible, key, delta);
        assert_eq!(moved, order.is_some(), "{key} by {delta}");
        let expected: Vec<&str> = order.into_iter().flatten().collect();
        assert_eq!(state.repo_order, expected, "{key} by {delta}");
    }
}
