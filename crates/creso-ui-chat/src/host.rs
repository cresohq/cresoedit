//! What the chat needs from the workspace it belongs to.
//!
//! The workspace implements [`ChatHost`]. The chat's logic is written as methods of [`Chat`], which
//! is any such workspace, so it runs inside an update of the workspace and never names its type.

use creso_chats_client::copy::ChatKey;
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use async_channel::Receiver;
use creso_agents::BackgroundTaskState;
use creso_core::{AppConfig, CoreError, Document, DocumentId, LanguageId};
use creso_git::GitRepo;
use creso_kit::component::diff::DiffFile;
use creso_kit::component::input::{EditorState, InputState};
use creso_kit::{App, Entity, FocusHandle, Subscription, Window, WindowId};
use creso_projects::ProjectFile;
use creso_ui_agents::targets::Offer;
use creso_ui_pilot::pilot::PilotProject;
use creso_ui_shared::user_error::{ErrorDomain, user_message};
use creso_ui_terminal::FollowedTask;

use super::conversation::ChatDiffOpenMode;
use super::settings_view::ProviderSettings;
use super::surface::{AgentPanelView, AgentStatusBadge, ChatWindowState};

/// A settings page the chat links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatSettingsPage {
    Providers,
    Delegation,
    Speech,
    /// The voice section at the end of the Speech page.
    Voice,
}

/// A diff of a chat's execution target.
pub struct TargetDiff {
    pub project: PathBuf,
    pub title: String,
    pub revision: String,
    pub files: Vec<DiffFile>,
    /// Tells whether the shown diff is still this one.
    pub fingerprint: u64,
}

impl fmt::Debug for TargetDiff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TargetDiff")
            .field("project", &self.project)
            .field("title", &self.title)
            .field("revision", &self.revision)
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

/// The workspace as the chat sees it.
///
/// Every method that changes something is called inside an update of the workspace. `cx` is then
/// the app of that update.
pub trait ChatHost: 'static {
    // The chat in this window.

    fn panel(&self) -> &Entity<AgentPanelView>;
    fn chat_window(&self) -> &ChatWindowState;
    fn chat_window_mut(&mut self) -> &mut ChatWindowState;
    fn window_id(&self) -> WindowId;
    /// Shows the state of the chats in the status bar.
    fn set_status_badge(&mut self, badge: AgentStatusBadge);

    // Notices in the status bar.

    fn show_info(&mut self, message: String);
    fn show_error(&mut self, message: String);
    /// The notice that is shown.
    fn notice(&self) -> Option<&str>;
    /// Removes the notice unless it is an error.
    fn clear_info(&mut self);

    // Settings.

    fn config(&self) -> &AppConfig;
    /// Save changes with [`Self::save_config`].
    fn config_mut(&mut self) -> &mut AppConfig;
    fn save_config(&self, cx: &mut App);
    fn open_settings_page(&mut self, page: ChatSettingsPage, window: &mut Window, cx: &mut App);
    /// Turns the tips in new chats off, as their switch in the settings does.
    fn turn_off_chat_tips(&mut self, cx: &mut App);
    /// The state of Settings → Providers while the settings are open.
    fn provider_settings(&self) -> Option<&ProviderSettings>;
    fn provider_settings_mut(&mut self) -> Option<&mut ProviderSettings>;

    // Layout, focus, and dialogs.

    /// Whether the chat fills the window as the agent view.
    fn is_chat_fullscreen(&self) -> bool;
    fn set_chat_fullscreen(&mut self, fullscreen: bool);
    /// Whether the navigation lists all projects instead of the chats of this one.
    fn is_overview_open(&self) -> bool;
    fn set_overview_open(&mut self, open: bool, cx: &mut App);
    /// Whether the navigation was hidden while it listed all projects. Opening or closing the list
    /// forgets that.
    fn is_overview_hidden(&self) -> bool;
    fn set_overview_hidden(&mut self, hidden: bool);
    /// The user hid or showed the navigation.
    fn navigation_changed(&mut self, window: &Window, cx: &mut App);
    /// Shows the list of all projects to somebody who asked for it, or goes back.
    fn toggle_overview(&mut self, window: &mut Window, cx: &mut App);
    /// The user switched between the agent and the editor, other than to look at a file.
    fn view_chosen(&mut self, window: &Window, cx: &mut App);
    fn focus_handle(&self) -> FocusHandle;
    fn focus_editor(&self, window: &mut Window, cx: &mut App);
    /// Focuses the diff in the center area, or else the editor.
    fn focus_center(&self, window: &mut Window, cx: &mut App);
    /// Whether a dialog covers the window.
    fn has_dialog(&self) -> bool;
    /// Closes the dialog without what else its Cancel does.
    fn drop_dialog(&mut self);
    /// Closes the dialog as Cancel does.
    fn close_dialog(&mut self, window: &mut Window, cx: &mut App);
    /// Shows the dialog that renames the chat `id`; `subscription` lives as long as it.
    fn open_rename_dialog(
        &mut self,
        id: ChatKey,
        input: Entity<InputState>,
        subscription: Subscription,
        window: &mut Window,
        cx: &mut App,
    );
    /// The chat that is being renamed, and its new name.
    fn rename_dialog(&self) -> Option<(ChatKey, &Entity<InputState>)>;

    // The project and its files.

    fn project_root(&self) -> Option<&Path>;
    fn project_files(&self) -> &[ProjectFile];
    /// Whether syntax support for `language` is there.
    fn language_installed(&self, language: LanguageId) -> bool;
    /// Open files (most recently used first), then recently closed ones.
    fn recent_paths(&self) -> Vec<PathBuf>;
    fn documents(&self) -> &[Document];
    fn document(&self, id: DocumentId) -> Option<&Document>;
    /// The document in the focused pane.
    fn active_document(&self) -> Option<&Document>;
    fn document_editor(&self, id: DocumentId) -> Option<&Entity<EditorState>>;
    fn show_document(&mut self, id: DocumentId, window: &mut Window, cx: &mut App);
    /// Opens a file, at a line and column if given.
    fn open_file(
        &mut self,
        path: PathBuf,
        position: Option<(usize, usize)>,
        window: &Window,
        cx: &mut App,
    );
    fn open_markdown(
        &mut self,
        name: String,
        content: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> DocumentId;
    /// Puts a file that was `loaded` from disk again into its tab.
    fn reload_document(
        &mut self,
        id: DocumentId,
        path: &Path,
        loaded: Result<Document, CoreError>,
        window: &mut Window,
        cx: &mut App,
    );
    /// Reads the Git state and the project's files again.
    fn refresh_project(&mut self, window: &Window, cx: &mut App);
    /// Files with edits that a rewind must not overwrite.
    fn unsaved_paths(&self) -> BTreeSet<PathBuf>;
    /// Undoes the file changes of the turn that `prompt_id` started, after asking.
    fn undo_turn_changes(&mut self, id: ChatKey, prompt_id: u64, window: &Window, cx: &mut App);

    // Git, the terminal, and other features.

    fn repository_of(&self, path: &Path) -> Option<GitRepo>;
    fn open_file_diff(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        mode: ChatDiffOpenMode,
        window: &Window,
        cx: &mut App,
    );
    fn show_target_diff(&mut self, diff: TargetDiff, cx: &mut App);
    /// The text selected in the terminal while it has the focus.
    fn terminal_selection(&self, window: &Window, cx: &App) -> Option<String>;
    /// Shows the output of a background task; `ended` tells when no more comes.
    fn open_background_output(
        &mut self,
        task: FollowedTask,
        ended: Option<Receiver<BackgroundTaskState>>,
        window: &mut Window,
        cx: &mut App,
    );
    fn create_skill(&mut self, name: &str, window: &mut Window, cx: &mut App);
    /// The execution targets extensions offer for new chats.
    fn target_offers(&self) -> Vec<Offer>;
    /// Lets the sidebar show the state of `pilot`.
    fn attach_pilot_indicator(&self, pilot: Entity<PilotProject>, cx: &mut App);

    /// Asks for a new one-time code of the computer `id`, which signed this one out.
    fn pair_computer_again(&mut self, id: &str, window: &mut Window, cx: &mut App);

    // What the chat reports.

    /// This window's chats now belong to another project, whose folder is `project`.
    fn chat_project_changed(&mut self, project: &Path, cx: &mut App);
    /// The window leaves the project its chats belonged to.
    fn chat_project_left(&mut self);
}

/// The chat of any workspace: its logic is written as methods of this type.
pub type Chat = dyn ChatHost;

impl Chat {
    /// Shows `message` in the status bar.
    pub fn set_info(&mut self, message: impl Into<String>) {
        self.show_info(message.into());
    }

    /// Shows `message` as an error in the status bar.
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.show_error(message.into());
    }

    /// Logs an error of an agent and shows it in the status bar.
    pub(super) fn report_error(&mut self, detail: impl std::fmt::Display) {
        let message = user_message(ErrorDomain::Agent, detail);
        tracing::error!(%message, domain = ?ErrorDomain::Agent, "user-visible error");
        self.set_error(message);
    }
}
