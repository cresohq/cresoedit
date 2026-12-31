//! Native GPU-rendered UI layer for CresoEdit built on GPUI (`creso-kit`).
// clippy.toml bans blocking I/O on the UI thread; unit tests are free to touch the filesystem.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

macro_rules! render_span {
    ($name:literal) => {
        creso_ui_shared::render_span!($name);
    };
}

mod actions;
mod agent_asks;
pub use agent_asks::tell_agent_asks;
mod agent_setup;
mod app_icons;
mod app_state;
mod assets;
mod bracket_colors;
mod breadcrumbs;
mod bug_report;
mod chat_host;
mod chats;
mod cli_command;
mod clock_format;
mod color_preview;
mod command_palette;
mod completion;
mod computers_panel;
mod creso_mcp;
mod desktop_shortcuts;
mod dock_icon;
mod editor_urls;
mod environments;
mod extension_dialogs;
mod extension_mcp;
mod extension_panel;
mod extension_settings;
mod file_find;
mod file_icon_view;
mod fold_targets;
mod formatter_install;
mod git_blame;
mod git_panel;
mod home_path;
mod icon_pack_registry;
mod import_chats;
mod inline_edit;
mod install_prompt;
mod interface_language;
mod keep_awake;
#[cfg(test)]
mod kit_tests;
mod language_addons;
mod language_tools;
mod launch;
mod live_call;
mod local_history;
pub use app_icons::bytes as app_icon_bytes;
mod memory;
pub use memory::release_unused as release_unused_memory;
mod menu;
mod minimap;
mod modals;
mod onboarding;
mod path_picker;
#[cfg(test)]
mod perf_harness;
mod pilot;
mod preview_toolbar;
mod project_rename;
mod projects_panel;
mod pull_requests;
mod quick_open_query;
mod remote_bridge;
mod resize_handle;
mod routines;
mod search_panel;
mod settings_modal;
mod shell_command;
mod sidebar;
mod snippets;
mod split_view;
mod ssh_remote;
mod sticky_scroll;
mod symbol_navigation;
mod tasks;
mod terminal_panel;
mod theme;
mod theme_picker;
mod todo_explorer;
mod ui_scale;
mod unsaved_backups;
mod updater;
mod user_error;
mod workspace;
mod workspace_profiles;

use creso_core::AppMetadata;
use creso_ui_shared::{clipboard, window_chrome, window_frame};
use thiserror::Error;
use tracing::info;

/// Errors that can occur while initializing or running the UI layer.
#[derive(Debug, Error)]
pub enum UiError {
    /// Opening an application window failed.
    #[error("failed to open editor window: {0}")]
    WindowOpen(String),
}

/// Starts the GPUI application event loop with the settings `main` read and restores saved
/// CresoEdit windows.
///
/// # Errors
///
/// Returns [`UiError`] if the application fails during initial setup.
pub fn run(mut config: creso_core::LoadedConfig) -> Result<(), UiError> {
    let metadata = AppMetadata::current();
    info!(
        app = metadata.name(),
        version = metadata.version(),
        "Launching CresoEdit UI"
    );

    let Some(launch) = launch::claim_instance() else {
        info!("Handed this launch to the running CresoEdit");
        return Ok(());
    };
    // Before anything reads them, and only in the instance that keeps running.
    creso_core::paths::relocate_legacy_files();

    let app = creso_kit::application().with_assets(assets::CresoAssets);
    app.on_reopen(|cx| {
        app_state::handle_reopen(cx);
    });
    // Quitting from the Dock asks the same as Quit in the menu.
    app.on_quit_request(app_state::quit_from_system);
    if cfg!(target_os = "macos") {
        // Finder, the Dock, `open`, and the `cresoedit` command hand their paths over as URLs.
        app.on_open_urls(launch.open_urls_handler());
    }
    app.run(move |cx| {
        creso_kit::init(cx);
        ui_scale::init(cx);
        config.config.language =
            interface_language::at_launch(config.config.language, config.first_start);
        interface_language::activate(&config.config.language);
        let ready = app_state::bootstrap(metadata, config, launch.has_paths(), cx);
        #[cfg(unix)]
        app_state::quit_on_termination_signals(cx);
        #[cfg(target_os = "macos")]
        agent_asks::hear_clicks(launch.open_chat_handler(), cx);
        if cfg!(target_os = "macos") {
            shell_command::register(cx);
        }
        cx.spawn(async move |cx| {
            let after_launch = ready.await;
            // The start needs far more memory than the open window.
            cx.update(memory::release_soon);
            if let Some(after_launch) = after_launch {
                cx.update(|cx| launch.start(after_launch, cx));
            }
        })
        .detach();
    });

    Ok(())
}
