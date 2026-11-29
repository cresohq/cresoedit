//! Git identity profiles and AI commit-message generation.

use std::fmt::Write as _;

use creso_core::GitProfile;
use creso_git::GitIdentity;
use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext, Context, Window};

use super::CresoWorkspace;
use crate::git_panel::AiCommitGenState;
use crate::modals::ActiveModal;

impl CresoWorkspace {
    pub(crate) fn apply_git_profile(
        &mut self,
        profile_id: &str,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(profile) = self
            .config
            .git_profiles
            .iter()
            .find(|p| p.id == profile_id)
            .cloned()
        else {
            self.set_error("Git profile not found.");
            cx.notify();
            return;
        };
        let Some(repo) = self.git_repo.clone() else {
            self.set_error("No Git repository in this project.");
            cx.notify();
            return;
        };

        let root_key = repo.root().to_string_lossy().to_string();
        let GitProfile {
            id,
            label,
            name,
            email,
        } = profile;
        self.config.git_profile_bindings.insert(root_key, id);
        self.persist_config_async(cx);

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { repo.set_local_identity(&name, &email) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(()) => {
                    ws.set_info(format!("Git profile “{label}” applied"));
                    ws.refresh_git_async(window, cx);
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Failed to apply Git profile: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(crate) fn add_git_profile(
        &mut self,
        label: &str,
        name: &str,
        email: &str,
        apply_now: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let label = label.trim();
        let name = name.trim();
        let email = email.trim();
        if label.is_empty() || name.is_empty() || email.is_empty() {
            self.set_error("Label, name, and email are required for a Git profile.");
            cx.notify();
            return;
        }
        let profile = GitProfile::new(label, name, email);
        let id = profile.id.clone();
        self.config.git_profiles.push(profile);
        self.persist_config_async(cx);
        if apply_now {
            self.apply_git_profile(&id, window, cx);
        } else {
            self.set_info("Git profile saved");
            cx.notify();
        }
    }
    pub(crate) fn remove_git_profile(&mut self, profile_id: &str, cx: &mut Context<'_, Self>) {
        self.config.git_profiles.retain(|p| p.id != profile_id);
        self.config
            .git_profile_bindings
            .retain(|_, bound| bound != profile_id);
        self.persist_config_async(cx);
        self.set_info("Git profile removed");
        cx.notify();
    }
    pub(crate) fn active_git_profile_label(&self) -> String {
        if let Some(repo) = self.git_repo.as_ref() {
            let root_key = repo.root().to_string_lossy().to_string();
            if let Some(profile) = self
                .config
                .git_profile_bindings
                .get(&root_key)
                .and_then(|id| self.config.git_profiles.iter().find(|p| p.id == *id))
            {
                return profile.label.clone();
            }
        }
        self.git_identity
            .as_ref()
            .map_or_else(|| String::from("Git profile"), GitIdentity::display_label)
    }
    pub(crate) fn open_git_profile_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let label = cx.new(|cx| InputState::new(window, cx).placeholder("Profile label (Work)"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("user.name"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("user.email"));
        label.update(cx, |state, cx| state.focus(window, cx));
        self.cancel_theme_preview(window, cx);
        self.active_modal = Some(ActiveModal::GitProfilePicker {
            label_input: label,
            name_input: name,
            email_input: email,
        });
        cx.notify();
    }
    pub(crate) fn git_generate_commit_message_async(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo.clone() else {
            self.set_error("No Git repository in this project.");
            cx.notify();
            return;
        };
        let Some(provider) = self.resolve_commit_message_provider() else {
            self.set_error(
                "No agent available for commit messages — install one in Settings → Agents, \
                 or pick a Commit message agent there.",
            );
            cx.notify();
            return;
        };
        if self.ai_commit_gen.is_busy() {
            self.set_info("Commit message generation already running…");
            cx.notify();
            return;
        }

        self.ai_commit_gen = AiCommitGenState::CollectingDiff;
        self.set_info(format!(
            "Generating commit message with {}…",
            provider.display_name()
        ));
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let diff_result = cx
                .background_executor()
                .spawn(async move {
                    let summary = repo.status()?;
                    let mut paths: Vec<(String, bool, bool)> = summary
                        .staged
                        .iter()
                        .map(|e| (e.path.clone(), true, false))
                        .collect();
                    if paths.is_empty() {
                        paths.extend(
                            summary
                                .unstaged
                                .iter()
                                .map(|e| (e.path.clone(), false, false)),
                        );
                        paths.extend(
                            summary
                                .untracked
                                .iter()
                                .map(|e| (e.path.clone(), false, true)),
                        );
                    }
                    let mut combined = String::new();
                    for (path, staged, untracked) in paths.into_iter().take(20) {
                        match repo.diff_file(&path, staged, untracked) {
                            Ok(diff) => {
                                if !diff.is_empty() {
                                    let _ = writeln!(combined, "{diff}");
                                }
                            }
                            Err(_) => continue,
                        }
                        if combined.len() > 12_000 {
                            combined.truncate(12_000);
                            combined.push_str("\n…(truncated)…\n");
                            break;
                        }
                    }
                    Ok::<String, creso_git::GitError>(combined)
                })
                .await;

            let _ = this.update(cx, |ws, cx| match diff_result {
                Ok(diff) if diff.trim().is_empty() => {
                    ws.ai_commit_gen = AiCommitGenState::Idle;
                    ws.set_error("No changes to summarize for a commit message.");
                    cx.notify();
                }
                Ok(diff) => {
                    let prompt = format!(
                        "Write a concise git commit message for the following diff. \
                         Reply with ONLY the commit message text (optional body), no quotes, \
                         no markdown fences, no explanation.\n\n{diff}"
                    );
                    if let Some(local_id) = ws.spawn_ephemeral_agent_session(provider, prompt, cx) {
                        ws.ai_commit_gen = AiCommitGenState::Running(local_id);
                        ws.set_info(format!(
                            "Generating commit message with {}…",
                            provider.display_name()
                        ));
                    } else {
                        ws.ai_commit_gen = AiCommitGenState::Idle;
                    }
                    cx.notify();
                }
                Err(err) => {
                    ws.ai_commit_gen = AiCommitGenState::Idle;
                    ws.set_error(format!("Failed to collect diff: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
