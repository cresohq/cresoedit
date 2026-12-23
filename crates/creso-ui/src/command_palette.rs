//! Workspace commands available in Quick Open after typing `>`.

use creso_core::AppConfig;
use gpui_kit::{Context, Window};

use crate::workspace::{CresoWorkspace, fold_commands, merge_conflicts};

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
        label: "Help: Run Setup Again",
        keywords: "onboarding first run wizard setup agents extensions",
        execute: CresoWorkspace::open_onboarding_wizard,
    },
    PaletteCommand {
        label: "Skills: Open Settings",
        keywords: "chat snippets saved prompts",
        execute: CresoWorkspace::open_skills_settings,
    },
    PaletteCommand {
        label: "Agents: Open Global Instructions (AGENTS.md)",
        keywords: "rules system prompt claude.md custom chat",
        execute: crate::settings_modal::global_instructions::open,
    },
    PaletteCommand {
        label: "Snippets: Configure Snippets",
        keywords: "user snippet file templates placeholders",
        execute: crate::snippets::configure_snippets,
    },
    PaletteCommand {
        label: "Remote: Connect to SSH Host…",
        keywords: "ssh remote server open folder",
        execute: crate::workspace::remote_project::open_ssh_connect,
    },
    PaletteCommand {
        label: "Remote: Reconnect",
        keywords: "ssh remote server connection",
        execute: crate::workspace::remote_project::reconnect_remote_project,
    },
    PaletteCommand {
        label: "Remote: Disconnect",
        keywords: "ssh remote server close connection",
        execute: crate::workspace::remote_project::disconnect_remote_project,
    },
    PaletteCommand {
        label: "Remote: Install Watch Helper",
        keywords: "ssh remote file watcher changes",
        execute: crate::workspace::remote_project::offer_remote_helper,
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
        label: "Git: Next Conflict",
        keywords: "merge conflict jump go to",
        execute: merge_conflicts::next_conflict,
    },
    PaletteCommand {
        label: "Git: Previous Conflict",
        keywords: "merge conflict jump go to",
        execute: merge_conflicts::previous_conflict,
    },
    PaletteCommand {
        label: "Git: Accept Current",
        keywords: "merge conflict resolve ours side",
        execute: merge_conflicts::accept_current,
    },
    PaletteCommand {
        label: "Git: Accept Incoming",
        keywords: "merge conflict resolve theirs side",
        execute: merge_conflicts::accept_incoming,
    },
    PaletteCommand {
        label: "Git: Accept Both",
        keywords: "merge conflict resolve sides",
        execute: merge_conflicts::accept_both,
    },
    PaletteCommand {
        label: "Git: Resolve Conflict with Agent",
        keywords: "ai merge conflict",
        execute: merge_conflicts::resolve_with_agent,
    },
    PaletteCommand {
        label: "Git: Resolve All Conflicts with Agent",
        keywords: "ai merge conflicts file",
        execute: merge_conflicts::resolve_all_with_agent,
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
        label: "Editor: Toggle Autosave",
        keywords: "save automatically files",
        execute: |workspace, window, cx| workspace.toggle_autosave(window, cx),
    },
    PaletteCommand {
        label: "Editor: Focus Other Split Pane",
        keywords: "pane editor cursor",
        execute: crate::workspace::navigation::focus_other_pane,
    },
    PaletteCommand {
        label: "View: Switch Sidebar Side",
        keywords: "position left right layout swap",
        execute: |workspace, _, cx| workspace.toggle_sidebar_position(cx),
    },
    PaletteCommand {
        label: "Tabs: Reopen Closed Tab",
        keywords: "undo restore file recently closed",
        execute: CresoWorkspace::reopen_closed_tab,
    },
    PaletteCommand {
        label: "Editor: Find References",
        keywords: "usages references symbol language extension",
        execute: crate::language_tools::navigation::find_references_command,
    },
    PaletteCommand {
        label: "Problems: Show",
        keywords: "diagnostics errors warnings lint language extension",
        execute: crate::language_tools::problems::open,
    },
    PaletteCommand {
        label: "Editor: Rename Symbol",
        keywords: "refactor rename symbol language extension",
        execute: crate::language_tools::navigation::rename_symbol_command,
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

/// Commands offered only while the sidebar has its Outline tab ("Outline in sidebar").
const OUTLINE_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: "Outline: Show Sidebar",
    keywords: "symbols structure functions classes",
    execute: CresoWorkspace::open_outline_panel,
}];

/// Commands offered only while Routines is on.
const ROUTINES_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: "Routines: Open",
    keywords: "schedule recurring repeat daily weekly agent prompt",
    execute: crate::workspace::pull_requests::open_routines_view,
}];

/// Commands available for alternate views of text buffers.
const TEXT_VIEW_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: "Toggle Extension Editor / Text",
    keywords: "csv tsv table grid spreadsheet text delimited",
    execute: crate::workspace::custom_editor::text_tabs::toggle,
}];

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

/// The commands of this platform that `config` turns on.
fn all_commands(config: &AppConfig) -> impl Iterator<Item = &'static PaletteCommand> {
    let outline: &[PaletteCommand] = if config.outline_sidebar {
        OUTLINE_COMMANDS
    } else {
        &[]
    };
    let platform: &[PaletteCommand] = if cfg!(target_os = "macos") {
        MACOS_COMMANDS
    } else {
        &[]
    };
    let routines: &[PaletteCommand] = if config.routines_enabled {
        ROUTINES_COMMANDS
    } else {
        &[]
    };
    COMMANDS
        .iter()
        .chain(outline)
        .chain(routines)
        .chain(platform)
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
    config: &AppConfig,
) -> Option<impl Iterator<Item = &'static PaletteCommand>> {
    let filter = command_filter(query)?;
    Some(all_commands(config).filter(move |command| command.matches(&filter)))
}

/// The commands matching `query` in `workspace`: [`matching_commands`] plus the ones of
/// enabled extensions. `None` for a file query.
pub(crate) fn workspace_commands(
    workspace: &CresoWorkspace,
    query: &str,
) -> Option<impl Iterator<Item = &'static PaletteCommand>> {
    let can_toggle = crate::workspace::custom_editor::text_tabs::can_toggle(workspace);
    Some(
        matching_commands(query, &workspace.config)?.chain(matching_extension_commands(
            query,
            TEXT_VIEW_COMMANDS,
            can_toggle,
        )),
    )
}

/// Commands for shared text views matching the query.
#[cfg(test)]
pub(crate) fn matching_text_view_commands(
    query: &str,
    can_toggle: bool,
) -> impl Iterator<Item = &'static PaletteCommand> {
    matching_extension_commands(query, TEXT_VIEW_COMMANDS, can_toggle)
}

/// The commands of an extension matching `query` (none while it is off).
fn matching_extension_commands(
    query: &str,
    commands: &'static [PaletteCommand],
    enabled: bool,
) -> impl Iterator<Item = &'static PaletteCommand> {
    let filter = command_filter(query).filter(|_| enabled);
    commands.iter().filter(move |command| {
        filter
            .as_ref()
            .is_some_and(|filter| command.matches(filter))
    })
}

/// The lowercase words after `>`, or `None` for a file query.
fn command_filter(query: &str) -> Option<String> {
    Some(query.trim_start().strip_prefix('>')?.to_ascii_lowercase())
}

impl PaletteCommand {
    fn matches(&self, filter: &str) -> bool {
        let label = self.label.to_ascii_lowercase();
        filter
            .split_whitespace()
            .all(|word| label.contains(word) || self.keywords.contains(word))
    }
}

#[cfg(test)]
mod tests;
