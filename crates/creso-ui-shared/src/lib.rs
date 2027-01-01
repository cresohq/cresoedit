//! Actions, presentation helpers, and shared UI state for CresoEdit.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

pub mod actions;
pub mod agent_profiles;
pub mod background_task;
pub mod clipboard;
pub mod clock_format;
pub mod coalesced_writer;
pub mod confirm_dialog;
pub mod count_badge;
pub mod dates;
pub mod documentation;
pub mod drag;
pub mod file_find;
pub mod file_icon_view;
pub mod gh_status;
pub mod icon_pack_registry;
pub mod input_history;
pub mod localized_input;
pub mod markdown_urls;
pub mod moving_folder;
pub mod resize_handle;
pub mod search_history;
pub mod selectable_markdown;
pub mod settings_section;
pub mod text;
pub mod toast_card;
pub mod view_helpers;
pub mod window_chrome;
pub mod window_frame;

/// Traces a render under `creso_render` in debug builds.
#[macro_export]
macro_rules! render_span {
    ($name:literal) => {
        #[cfg(debug_assertions)]
        let _render_span = tracing::trace_span!(target: "creso_render", $name).entered();
    };
}

pub mod user_error;
