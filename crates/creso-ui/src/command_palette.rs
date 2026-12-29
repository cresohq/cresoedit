//! Workspace commands available in Quick Open after typing `>`.

use creso_core::AppConfig;
use creso_i18n::Key;
use creso_kit::{Context, Window};

use crate::workspace::{CresoWorkspace, fold_commands, merge_conflicts};

pub(crate) struct PaletteCommand {
    pub(crate) label: Key,
    keywords: &'static str,
    execute: fn(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>),
}

/// Labels use a `Category: Action` prefix so typing the category (e.g. `git`) finds all related
/// commands as the palette grows.
const COMMANDS: &[PaletteCommand] = &[
    PaletteCommand {
        label: tr_key!("app.command_palette.settings_open"),
        keywords: "preferences config",
        execute: CresoWorkspace::open_settings_modal,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.help_report_a_bug"),
        keywords: "issue feedback diagnostics logs",
        execute: |_, window, cx| crate::bug_report::open(false, window, cx),
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.help_run_setup_again"),
        keywords: "onboarding first run wizard setup agents extensions",
        execute: CresoWorkspace::open_onboarding_wizard,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.skills_open_settings"),
        keywords: "chat snippets saved prompts",
        execute: CresoWorkspace::open_skills_settings,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.agents_open_global_instructions_agents"),
        keywords: "rules system prompt claude.md custom chat",
        execute: crate::settings_modal::global_instructions::open,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.snippets_configure_snippets"),
        keywords: "user snippet file templates placeholders",
        execute: crate::snippets::configure_snippets,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.remote_connect_to_ssh_host"),
        keywords: "ssh remote server open folder",
        execute: crate::workspace::remote_project::open_ssh_connect,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.remote_reconnect"),
        keywords: "ssh remote server connection",
        execute: crate::workspace::remote_project::reconnect_remote_project,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.remote_disconnect"),
        keywords: "ssh remote server close connection",
        execute: crate::workspace::remote_project::disconnect_remote_project,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.remote_install_watch_helper"),
        keywords: "ssh remote file watcher changes",
        execute: crate::workspace::remote_project::offer_remote_helper,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.projects_show_sidebar"),
        keywords: "project manager",
        execute: CresoWorkspace::open_project_manager,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_show_sidebar"),
        keywords: "source control scm panel",
        execute: CresoWorkspace::open_git_panel,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.search_find_in_project"),
        keywords: "workspace sidebar",
        execute: CresoWorkspace::focus_project_search,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.files_show_explorer"),
        keywords: "tree sidebar",
        execute: CresoWorkspace::focus_file_explorer,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.files_show_local_history"),
        keywords: "timeline versions restore undo agent changes",
        execute: CresoWorkspace::show_active_file_history,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.files_collapse_all_folders"),
        keywords: "explorer tree fold",
        execute: CresoWorkspace::collapse_all_explorer_folders,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.projects_open_folder"),
        keywords: "directory",
        execute: |_, window, cx| CresoWorkspace::open_folder_dialog(window, cx),
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.search_find_in_file"),
        keywords: "editor document",
        execute: |workspace, window, cx| {
            if let Some(doc_id) = workspace.active_focused_doc_id() {
                workspace.open_file_find(doc_id, window, cx);
            }
        },
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_select_all_occurrences"),
        keywords: "multi cursor multiple selections matches",
        execute: CresoWorkspace::select_all_occurrences,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_edit_with_agent"),
        keywords: "ai inline edit selection rewrite refactor prompt instruction",
        execute: crate::inline_edit::open,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_fold"),
        keywords: "collapse region block code folding",
        execute: fold_commands::fold_at_cursor,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_unfold"),
        keywords: "expand region block code folding",
        execute: fold_commands::unfold_at_cursor,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_fold_all"),
        keywords: "collapse all regions blocks code folding",
        execute: fold_commands::fold_all,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_unfold_all"),
        keywords: "expand all regions blocks code folding",
        execute: fold_commands::unfold_all,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_switch_branch"),
        keywords: "checkout",
        execute: CresoWorkspace::open_branch_switcher,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_toggle_inline_blame"),
        keywords: "author history commit annotation",
        execute: CresoWorkspace::toggle_inline_blame,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_next_conflict"),
        keywords: "merge conflict jump go to",
        execute: merge_conflicts::next_conflict,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_previous_conflict"),
        keywords: "merge conflict jump go to",
        execute: merge_conflicts::previous_conflict,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_accept_current"),
        keywords: "merge conflict resolve ours side",
        execute: merge_conflicts::accept_current,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_accept_incoming"),
        keywords: "merge conflict resolve theirs side",
        execute: merge_conflicts::accept_incoming,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_accept_both"),
        keywords: "merge conflict resolve sides",
        execute: merge_conflicts::accept_both,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_resolve_conflict_with_agent"),
        keywords: "ai merge conflict",
        execute: merge_conflicts::resolve_with_agent,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.git_resolve_all_conflicts_with_agent"),
        keywords: "ai merge conflicts file",
        execute: merge_conflicts::resolve_all_with_agent,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.theme_choose_color"),
        keywords: "appearance picker",
        execute: CresoWorkspace::open_theme_picker,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.terminal_toggle"),
        keywords: "shell",
        execute: CresoWorkspace::toggle_terminal,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.terminal_find"),
        keywords: "search scrollback output",
        execute: CresoWorkspace::find_in_terminal,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_toggle_minimap"),
        keywords: "overview scroll map",
        execute: |workspace, _, cx| workspace.toggle_minimap(cx),
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.tasks_run_task"),
        keywords: "run command script build test terminal",
        execute: crate::tasks::open_run_task_picker,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_toggle_split"),
        keywords: "pane layout",
        execute: CresoWorkspace::toggle_split_editor,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_toggle_show_whitespace"),
        keywords: "spaces tabs invisibles indentation trailing",
        execute: CresoWorkspace::toggle_show_whitespace,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_toggle_autosave"),
        keywords: "save automatically files",
        execute: |workspace, window, cx| workspace.toggle_autosave(window, cx),
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_focus_other_split_pane"),
        keywords: "pane editor cursor",
        execute: crate::workspace::navigation::focus_other_pane,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.view_switch_sidebar_side"),
        keywords: "position left right layout swap",
        execute: |workspace, _, cx| workspace.toggle_sidebar_position(cx),
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.tabs_reopen_closed_tab"),
        keywords: "undo restore file recently closed",
        execute: CresoWorkspace::reopen_closed_tab,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_find_references"),
        keywords: "usages references symbol language extension",
        execute: crate::language_tools::navigation::find_references_command,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.problems_show"),
        keywords: "diagnostics errors warnings lint language extension",
        execute: crate::language_tools::problems::open,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.editor_rename_symbol"),
        keywords: "refactor rename symbol language extension",
        execute: crate::language_tools::navigation::rename_symbol_command,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.navigation_go_back"),
        keywords: "history previous location jump return",
        execute: crate::workspace::navigation::go_back,
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.navigation_go_forward"),
        keywords: "history next location jump",
        execute: crate::workspace::navigation::go_forward,
    },
];

/// Commands offered only while the sidebar has its Outline tab ("Outline in sidebar").
const OUTLINE_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: tr_key!("app.command_palette.outline_show_sidebar"),
    keywords: "symbols structure functions classes",
    execute: CresoWorkspace::open_outline_panel,
}];

/// Commands offered only while Routines is on.
const ROUTINES_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: tr_key!("app.command_palette.routines_open"),
    keywords: "schedule recurring repeat daily weekly agent prompt",
    execute: crate::workspace::pull_requests::open_routines_view,
}];

/// Commands available for alternate views of text buffers.
const TEXT_VIEW_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: tr_key!("app.command_palette.toggle_extension_editor_text"),
    keywords: "csv tsv table grid spreadsheet text delimited",
    execute: crate::workspace::custom_editor::text_tabs::toggle,
}];

/// Commands that only exist on macOS.
const MACOS_COMMANDS: &[PaletteCommand] = &[
    PaletteCommand {
        label: tr_key!("app.command_palette.shell_command_install_cresoedit"),
        keywords: "terminal cli path open from command line",
        execute: |_, _, cx| crate::shell_command::install(cx),
    },
    PaletteCommand {
        label: tr_key!("app.command_palette.shell_command_uninstall_cresoedit"),
        keywords: "terminal cli path remove command line",
        execute: |_, _, cx| crate::shell_command::uninstall(cx),
    },
];

/// Commands that exist on Linux and macOS.
#[cfg(unix)]
const UNIX_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: tr_key!("app.command_palette.install_cresocli"),
    keywords: "shell path agent chat command line download",
    execute: crate::cli_command::show_and_install,
}];
#[cfg(not(unix))]
const UNIX_COMMANDS: &[PaletteCommand] = &[];

/// Commands of Creso Pilot, only while it is turned on.
const PILOT_COMMANDS: &[PaletteCommand] = &[PaletteCommand {
    label: tr_key!("app.command_palette.creso_pilot_open"),
    keywords: "ai agent queue issues autonomous",
    execute: crate::workspace::pull_requests::open_pilot_view,
}];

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
    let pilot: &[PaletteCommand] = if config.ai_workspace.pilot {
        PILOT_COMMANDS
    } else {
        &[]
    };
    COMMANDS
        .iter()
        .chain(outline)
        .chain(pilot)
        .chain(routines)
        .chain(platform)
        .chain(UNIX_COMMANDS)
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
    Some(query.trim_start().strip_prefix('>')?.to_lowercase())
}

impl PaletteCommand {
    fn matches(&self, filter: &str) -> bool {
        // English words find a command in every language.
        let label = self.label.text().to_lowercase();
        let english = self.label.english().to_ascii_lowercase();
        filter.split_whitespace().all(|word| {
            label.contains(word) || english.contains(word) || self.keywords.contains(word)
        })
    }
}

#[cfg(test)]
mod tests;
