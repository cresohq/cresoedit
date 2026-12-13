use super::{
    COMMANDS, all_commands, matching_commands, matching_hex_commands, matching_table_commands,
};
use creso_core::AppConfig;

fn matching(query: &str) -> Option<Vec<&'static str>> {
    matching_commands(query, &AppConfig::default())
        .map(|commands| commands.map(|command| command.label).collect())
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
        (">Skills", "Skills: Open Settings"),
        (">saved prompts", "Skills: Open Settings"),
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
    let first = matching(">install cli").and_then(|labels| labels.first().copied());
    let expected =
        cfg!(target_os = "macos").then_some("Shell Command: Install \"cresoedit\" Command");
    assert_eq!(first, expected);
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
fn routines_command_follows_the_routines_setting() {
    assert_eq!(matching(">routines"), Some(vec![]));
    let on = AppConfig {
        routines_enabled: true,
        ..AppConfig::default()
    };
    let labels: Option<Vec<_>> =
        matching_commands(">routines", &on).map(|found| found.map(|c| c.label).collect());
    assert_eq!(labels, Some(vec!["Routines: Open"]));
    assert_eq!(
        all_commands(&on).count(),
        all_commands(&AppConfig::default()).count() + 1
    );
}

#[test]
fn git_commands_share_git_prefix() {
    let git_labels: Vec<_> = COMMANDS
        .iter()
        .filter(|command| {
            command.label.to_ascii_lowercase().contains("git")
                || command.keywords.contains("scm")
                || command.keywords.contains("checkout")
        })
        .map(|command| command.label)
        .collect();
    assert_eq!(
        git_labels,
        [
            "Git: Show Sidebar",
            "Git: Switch Branch",
            "Git: Toggle Inline Blame",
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
fn open_as_hex_is_offered_only_with_the_hex_editor() {
    let labels = |query, on| -> Vec<_> {
        matching_hex_commands(query, on)
            .map(|command| command.label)
            .collect()
    };
    assert_eq!(labels(">hex", true), ["Files: Open as Hex"]);
    assert_eq!(labels(">binary", true), ["Files: Open as Hex"]);
    for (query, on) in [(">hex", false), ("hex", true), (">settings", true)] {
        assert_eq!(labels(query, on).len(), 0, "query: {query}");
    }
}

#[test]
fn the_table_toggle_is_offered_only_with_creso_tables() {
    let labels = |query, on| -> Vec<_> {
        matching_table_commands(query, on)
            .map(|command| command.label)
            .collect()
    };
    assert_eq!(labels(">table", true), ["Tables: Toggle Table View"]);
    assert_eq!(labels(">csv", true), ["Tables: Toggle Table View"]);
    for (query, on) in [(">csv", false), ("csv", true), (">settings", true)] {
        assert_eq!(labels(query, on).len(), 0, "query: {query}");
    }
}
