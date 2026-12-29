use super::{COMMANDS, all_commands, matching_commands, matching_text_view_commands};
use crate::actions::{KeyStyle, SHORTCUT_SPECS, default_keys};
use creso_core::AppConfig;

fn matching(query: &str) -> Option<Vec<&'static str>> {
    matching_commands(query, &AppConfig::default())
        .map(|commands| commands.map(|command| command.label.text()).collect())
}

#[test]
fn prefix_distinguishes_commands_from_file_queries() {
    assert!(matching("").is_none());
    assert!(matching("settings").is_none());
    assert!(matching("src/a>b.rs").is_none());
    assert_eq!(
        matching(" > ").map(|labels| labels.len()),
        Some(all_commands(&AppConfig::default()).count())
    );
    assert_eq!(matching(">unknown"), Some(Vec::new()));
}

#[test]
fn navigation_commands_match_names_and_aliases() {
    for (query, first_label) in [
        (">SETTINGS", "Settings: Open"),
        (">run setup", "Help: Run Setup Again"),
        (">onboarding", "Help: Run Setup Again"),
        (">Skills", "Skills: Open Settings"),
        (">saved prompts", "Skills: Open Settings"),
        (">agents.md", "Agents: Open Global Instructions (AGENTS.md)"),
        (">project", "Projects: Show Sidebar"),
        (">git", "Git: Show Sidebar"),
        (">search", "Search: Find in Project"),
        (">control source", "Git: Show Sidebar"),
        ("> search file", "Search: Find in File"),
        (">git branch", "Git: Switch Branch"),
        (">git blame", "Git: Toggle Inline Blame"),
        (">theme", "Theme: Choose Color"),
        (">terminal", "Terminal: Toggle"),
        (">terminal find", "Terminal: Find"),
        (">scrollback", "Terminal: Find"),
        (">collapse folders", "Files: Collapse All Folders"),
        (">whitespace", "Editor: Toggle Show Whitespace"),
        (">invisibles", "Editor: Toggle Show Whitespace"),
        (">occurrences", "Editor: Select All Occurrences"),
        (">multi cursor", "Editor: Select All Occurrences"),
        (">run task", "Tasks: Run Task"),
        (">tasks", "Tasks: Run Task"),
        (">configure snippets", "Snippets: Configure Snippets"),
        (">code folding", "Editor: Fold"),
        (">unfold all", "Editor: Unfold All"),
        (">autosave", "Editor: Toggle Autosave"),
        (">switch side", "View: Switch Sidebar Side"),
        (">other split", "Editor: Focus Other Split Pane"),
        (">go back", "Navigation: Go Back"),
        (">forward", "Navigation: Go Forward"),
        (">previous location", "Navigation: Go Back"),
    ] {
        let first_match = matching(query).and_then(|labels| labels.first().copied());
        assert_eq!(first_match, Some(first_label), "query: {query}");
    }
}

#[test]
fn the_shell_command_entries_exist_only_on_macos() {
    let first = matching(">install cresoedit").and_then(|labels| labels.first().copied());
    let expected =
        cfg!(target_os = "macos").then_some("Shell Command: Install \"cresoedit\" Command");
    assert_eq!(first, expected);
}

#[test]
fn the_terminal_program_is_offered_where_it_exists() {
    let expected = if cfg!(unix) {
        vec!["Install the \"cresocli\" Terminal Command"]
    } else {
        Vec::new()
    };
    assert_eq!(matching(">cresocli"), Some(expected));
}

#[test]
fn outline_commands_follow_the_outline_setting() {
    assert_eq!(matching(">outline"), Some(vec!["Outline: Show Sidebar"]));
    let off = AppConfig {
        outline_sidebar: false,
        ..AppConfig::default()
    };
    assert_eq!(
        matching_commands(">outline", &off).map(Iterator::count),
        Some(0)
    );
    assert_eq!(
        all_commands(&off).count() + 1,
        all_commands(&AppConfig::default()).count()
    );
}

#[test]
fn pilot_command_follows_the_pilot_setting() {
    assert_eq!(matching(">pilot"), Some(vec!["Creso Pilot: Open"]));
    let mut off = AppConfig::default();
    off.ai_workspace.pilot = false;
    assert_eq!(
        matching_commands(">pilot", &off).map(Iterator::count),
        Some(0)
    );
}

#[test]
fn routines_command_follows_the_routines_setting() {
    assert_eq!(matching(">routines"), Some(vec!["Routines: Open"]));
    let off = AppConfig {
        routines_enabled: false,
        ..AppConfig::default()
    };
    assert_eq!(
        matching_commands(">routines", &off).map(Iterator::count),
        Some(0)
    );
    assert_eq!(
        all_commands(&off).count() + 1,
        all_commands(&AppConfig::default()).count()
    );
}

/// `docs/user/keyboard-shortcuts.md` promises this. Command Search is Quick Open with `>`
/// itself, and deleting to the end of the line edits text.
#[test]
fn every_action_without_a_default_key_is_a_command() {
    for spec in SHORTCUT_SPECS {
        if !default_keys(spec, KeyStyle::Mac).is_empty()
            || ["command_search", "delete_to_end_of_line"].contains(&spec.id)
        {
            continue;
        }
        assert_ne!(
            matching(&format!(">{}", spec.label.text())),
            Some(Vec::new()),
            "no command for {}",
            spec.id
        );
    }
}

#[test]
fn git_commands_share_git_prefix() {
    let git_labels: Vec<_> = COMMANDS
        .iter()
        .filter(|command| {
            command.label.text().to_ascii_lowercase().contains("git")
                || command.keywords.contains("scm")
                || command.keywords.contains("checkout")
        })
        .map(|command| command.label.text())
        .collect();
    assert_eq!(
        git_labels,
        [
            "Git: Show Sidebar",
            "Git: Switch Branch",
            "Git: Toggle Inline Blame",
            "Git: Next Conflict",
            "Git: Previous Conflict",
            "Git: Accept Current",
            "Git: Accept Incoming",
            "Git: Accept Both",
            "Git: Resolve Conflict with Agent",
            "Git: Resolve All Conflicts with Agent",
        ]
    );
    for label in git_labels {
        assert!(
            label.starts_with("Git:"),
            "Git-related command must start with 'Git:': {label}"
        );
    }
}

#[test]
fn the_view_toggle_is_offered_only_for_shared_text_editors() {
    let labels = |query, on| -> Vec<_> {
        matching_text_view_commands(query, on)
            .map(|command| command.label.text())
            .collect()
    };
    assert_eq!(labels(">table", true), ["Toggle Extension Editor / Text"]);
    assert_eq!(labels(">csv", true), ["Toggle Extension Editor / Text"]);
    for (query, on) in [(">csv", false), ("csv", true), (">settings", true)] {
        assert_eq!(labels(query, on).len(), 0, "query: {query}");
    }
}
