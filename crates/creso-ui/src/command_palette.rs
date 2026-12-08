//! Workspace commands available in Quick Open after typing `>`.

use gpui_kit::{Context, Window};

use crate::workspace::CresoWorkspace;
use crate::workspace::fold_commands;

pub(crate) struct PaletteCommand {
    pub(crate) label: &'static str,
    keywords: &'static str,
    execute: fn(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>),
}

/// Labels use a `Category: Action` prefix so typing the category (e.g. `git`) finds all related
/// commands as the palette grows.
const COMMANDS: &[PaletteCommand] = &[
    PaletteCommand {
        label: "Settings: Open",
        keywords: "preferences config",
        execute: CresoWorkspace::open_settings_modal,
    },
    PaletteCommand {
        label: "Help: Report a Bug",
        keywords: "issue feedback diagnostics logs",
        execute: |_, window, cx| crate::bug_report::open(false, window, cx),
    },
    PaletteCommand {
        label: "Skills: Open Settings",
        keywords: "chat snippets saved prompts",
        execute: CresoWorkspace::open_skills_settings,
    },
    PaletteCommand {
        label: "Snippets: Configure Snippets",
        keywords: "user snippet file templates placeholders",
        execute: crate::snippets::configure_snippets,
    },
    PaletteCommand {
        label: "Projects: Show Sidebar",
        keywords: "project manager",
        execute: CresoWorkspace::open_project_manager,
    },
    PaletteCommand {
        label: "Git: Show Sidebar",
        keywords: "source control scm panel",
        execute: CresoWorkspace::open_git_panel,
    },
    PaletteCommand {
        label: "Outline: Show Sidebar",
        keywords: "symbols structure functions classes",
        execute: CresoWorkspace::open_outline_panel,
    },
    PaletteCommand {
        label: "Search: Find in Project",
        keywords: "workspace sidebar",
        execute: CresoWorkspace::focus_project_search,
    },
    PaletteCommand {
        label: "Files: Show Explorer",
        keywords: "tree sidebar",
        execute: CresoWorkspace::focus_file_explorer,
    },
    PaletteCommand {
        label: "Files: Show Local History",
        keywords: "timeline versions restore undo agent changes",
        execute: CresoWorkspace::show_active_file_history,
    },
    PaletteCommand {
        label: "Files: Collapse All Folders",
        keywords: "explorer tree fold",
        execute: CresoWorkspace::collapse_all_explorer_folders,
    },
    PaletteCommand {
        label: "Projects: Open Folder",
        keywords: "directory",
        execute: |_, window, cx| CresoWorkspace::open_folder_dialog(window, cx),
    },
    PaletteCommand {
        label: "Search: Find in File",
        keywords: "editor document",
        execute: |workspace, window, cx| {
            if let Some(doc_id) = workspace.active_focused_doc_id() {
                workspace.open_file_find(doc_id, window, cx);
            }
        },
    },
    PaletteCommand {
        label: "Editor: Select All Occurrences",
        keywords: "multi cursor multiple selections matches",
        execute: CresoWorkspace::select_all_occurrences,
    },
    PaletteCommand {
        label: "Editor: Edit with Agent",
        keywords: "ai inline edit selection rewrite refactor prompt instruction",
        execute: crate::inline_edit::open,
    },
    PaletteCommand {
        label: "Editor: Fold",
        keywords: "collapse region block code folding",
        execute: fold_commands::fold_at_cursor,
    },
    PaletteCommand {
        label: "Editor: Unfold",
        keywords: "expand region block code folding",
        execute: fold_commands::unfold_at_cursor,
    },
    PaletteCommand {
        label: "Editor: Fold All",
        keywords: "collapse all regions blocks code folding",
        execute: fold_commands::fold_all,
    },
    PaletteCommand {
        label: "Editor: Unfold All",
        keywords: "expand all regions blocks code folding",
        execute: fold_commands::unfold_all,
    },
    PaletteCommand {
        label: "Git: Switch Branch",
        keywords: "checkout",
        execute: CresoWorkspace::open_branch_switcher,
    },
    PaletteCommand {
        label: "Git: Toggle Inline Blame",
        keywords: "author history commit annotation",
        execute: CresoWorkspace::toggle_inline_blame,
    },
    PaletteCommand {
        label: "Theme: Choose Color",
        keywords: "appearance picker",
        execute: CresoWorkspace::open_theme_picker,
    },
    PaletteCommand {
        label: "Creso Pilot: Open",
        keywords: "ai agent queue issues autonomous",
        execute: crate::workspace::pull_requests::open_pilot_view,
    },
    PaletteCommand {
        label: "Terminal: Toggle",
        keywords: "shell",
        execute: CresoWorkspace::toggle_terminal,
    },
    PaletteCommand {
        label: "Terminal: Find",
        keywords: "search scrollback output",
        execute: CresoWorkspace::find_in_terminal,
    },
    PaletteCommand {
        label: "Editor: Toggle Minimap",
        keywords: "overview scroll map",
        execute: |workspace, _, cx| workspace.toggle_minimap(cx),
    },
    PaletteCommand {
        label: "Tasks: Run Task",
        keywords: "run command script build test terminal",
        execute: crate::tasks::open_run_task_picker,
    },
    PaletteCommand {
        label: "Editor: Toggle Split",
        keywords: "pane layout",
        execute: CresoWorkspace::toggle_split_editor,
    },
    PaletteCommand {
        label: "Editor: Toggle Show Whitespace",
        keywords: "spaces tabs invisibles indentation trailing",
        execute: CresoWorkspace::toggle_show_whitespace,
    },
    PaletteCommand {
        label: "Tabs: Reopen Closed Tab",
        keywords: "undo restore file recently closed",
        execute: CresoWorkspace::reopen_closed_tab,
    },
    PaletteCommand {
        label: "Navigation: Go Back",
        keywords: "history previous location jump return",
        execute: crate::workspace::navigation::go_back,
    },
    PaletteCommand {
        label: "Navigation: Go Forward",
        keywords: "history next location jump",
        execute: crate::workspace::navigation::go_forward,
    },
];

/// Commands that only exist on macOS.
const MACOS_COMMANDS: &[PaletteCommand] = &[
    PaletteCommand {
        label: "Shell Command: Install \"cresoedit\" Command",
        keywords: "terminal cli path open from command line",
        execute: |_, _, cx| crate::shell_command::install(cx),
    },
    PaletteCommand {
        label: "Shell Command: Uninstall \"cresoedit\" Command",
        keywords: "terminal cli path remove command line",
        execute: |_, _, cx| crate::shell_command::uninstall(cx),
    },
];

/// The commands of this platform.
fn all_commands() -> impl Iterator<Item = &'static PaletteCommand> {
    let platform: &[PaletteCommand] = if cfg!(target_os = "macos") {
        MACOS_COMMANDS
    } else {
        &[]
    };
    COMMANDS.iter().chain(platform)
}

impl PaletteCommand {
    pub(crate) fn run(
        &self,
        workspace: &mut CresoWorkspace,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) {
        workspace.dismiss_modal(window, cx);
        (self.execute)(workspace, window, cx);
    }
}

pub(crate) fn matching_commands(
    query: &str,
) -> Option<impl Iterator<Item = &'static PaletteCommand>> {
    let filter = query.trim_start().strip_prefix('>')?.to_ascii_lowercase();
    Some(all_commands().filter(move |command| {
        let label = command.label.to_ascii_lowercase();
        filter
            .split_whitespace()
            .all(|word| label.contains(word) || command.keywords.contains(word))
    }))
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, all_commands, matching_commands};

    #[test]
    fn prefix_distinguishes_commands_from_file_queries() {
        assert!(matching_commands("").is_none());
        assert!(matching_commands("settings").is_none());
        assert!(matching_commands("src/a>b.rs").is_none());
        assert_eq!(
            matching_commands(" > ").map(Iterator::count),
            Some(all_commands().count())
        );
        assert_eq!(matching_commands(">unknown").map(Iterator::count), Some(0));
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
            let first_match = matching_commands(query)
                .and_then(|mut commands| commands.next())
                .map(|command| command.label);
            assert_eq!(first_match, Some(first_label), "query: {query}");
        }
    }

    #[test]
    fn the_shell_command_entries_exist_only_on_macos() {
        let first = matching_commands(">install cli")
            .and_then(|mut commands| commands.next())
            .map(|command| command.label);
        let expected =
            cfg!(target_os = "macos").then_some("Shell Command: Install \"cresoedit\" Command");
        assert_eq!(first, expected);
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
}
