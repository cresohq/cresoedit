//! Git identity profiles and AI commit-message generation.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::PathBuf;

use creso_core::GitProfile;
use creso_git::GitIdentity;
use creso_kit::component::input::InputState;
use creso_kit::{AppContext, Context, Window};

use super::CresoWorkspace;
use crate::agent_registry::EphemeralRequest;
use crate::git_panel::AiCommitGenState;
use crate::modals::ActiveModal;

/// Soft cap for the diff embedded in the commit-message agent prompt.
const AI_COMMIT_DIFF_MAX_CHARS: usize = 8_000;

/// Returns the saved profile matching `identity` (`user.name` exact after trim, `user.email`
/// case-insensitive after trim), if any.
#[must_use]
pub(crate) fn find_matching_git_profile<'a>(
    identity: &GitIdentity,
    profiles: &'a [GitProfile],
) -> Option<&'a GitProfile> {
    if !identity.is_complete() {
        return None;
    }
    let name = identity.name.trim();
    let email = identity.email.trim();
    profiles.iter().find(|profile| {
        profile.name.trim() == name && profile.email.trim().eq_ignore_ascii_case(email)
    })
}

/// Derives a unique default profile label for `identity` when the user does not enter one.
#[must_use]
pub(crate) fn default_git_profile_label(identity: &GitIdentity, existing: &[GitProfile]) -> String {
    let name = identity.name.trim();
    let email = identity.email.trim();
    let base = if !name.is_empty() {
        name
    } else if !email.is_empty() {
        email
    } else {
        tr!("git.git_profiles.default")
    };
    let taken = |candidate: &str| {
        existing
            .iter()
            .any(|profile| profile.label.trim().eq_ignore_ascii_case(candidate))
    };
    if !taken(base) {
        return base.to_owned();
    }
    if !name.is_empty() && !email.is_empty() {
        let with_email = format!("{name} ({email})");
        if !taken(&with_email) {
            return with_email;
        }
    }
    for suffix in 2u32..=u32::MAX {
        let candidate = format!("{base} {suffix}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    base.to_owned()
}

/// Initial `(user.name, user.email)` values pre-filled when opening the Git profile picker.
///
/// Pre-fills the active repository identity when it is not yet saved as a profile, so the user
/// does not have to retype their own name and email.
#[must_use]
pub(crate) fn initial_git_profile_inputs(
    identity: Option<&GitIdentity>,
    profiles: &[GitProfile],
) -> (String, String) {
    let Some(identity) = identity else {
        return (String::new(), String::new());
    };
    let name = identity.name.trim();
    let email = identity.email.trim();
    if (name.is_empty() && email.is_empty())
        || find_matching_git_profile(identity, profiles).is_some()
    {
        return (String::new(), String::new());
    }
    (name.to_owned(), email.to_owned())
}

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
            self.set_error(tr!("git.git_profiles.git_profile_not_found"));
            cx.notify();
            return;
        };
        let Some(repo) = self.git.repo.clone() else {
            self.set_error(tr!("git.git_profiles.no_git_repository_in_this_project"));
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
                    ws.set_info(tr!("git.git_profiles.git_profile_applied", label));
                    ws.refresh_git_async(window, cx);
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(tr!("git.git_profiles.failed_to_apply_git_profile", err));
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
        if name.is_empty() || email.is_empty() {
            self.set_error(tr!("git.git_profiles.name_and_email_are_required_for"));
            cx.notify();
            return;
        }
        let resolved_label = if label.is_empty() {
            default_git_profile_label(
                &GitIdentity {
                    name: name.to_owned(),
                    email: email.to_owned(),
                },
                &self.config.git_profiles,
            )
        } else {
            label.to_owned()
        };
        let profile = GitProfile::new(resolved_label, name, email);
        let id = profile.id.clone();
        self.config.git_profiles.push(profile);
        self.persist_config_async(cx);
        if apply_now {
            self.apply_git_profile(&id, window, cx);
        } else {
            self.set_info(tr!("git.git_profiles.git_profile_saved"));
            cx.notify();
        }
    }
    pub(crate) fn save_current_git_identity(
        &mut self,
        custom_label: Option<&str>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(identity) = self.git.identity.clone().filter(GitIdentity::is_complete) else {
            self.set_error(tr!("git.git_profiles.no_active_git_identity_user_name"));
            cx.notify();
            return;
        };
        if let Some(existing) = find_matching_git_profile(&identity, &self.config.git_profiles) {
            let id = existing.id.clone();
            self.apply_git_profile(&id, window, cx);
            return;
        }
        let label = custom_label
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map_or_else(
                || default_git_profile_label(&identity, &self.config.git_profiles),
                ToOwned::to_owned,
            );
        self.add_git_profile(&label, &identity.name, &identity.email, true, window, cx);
    }
    pub(crate) fn remove_git_profile(&mut self, profile_id: &str, cx: &mut Context<'_, Self>) {
        self.config.git_profiles.retain(|p| p.id != profile_id);
        self.config
            .git_profile_bindings
            .retain(|_, bound| bound != profile_id);
        self.persist_config_async(cx);
        self.set_info(tr!("git.git_profiles.git_profile_removed"));
        cx.notify();
    }
    pub(crate) fn active_git_profile_label(&self) -> String {
        if let Some(repo) = self.git.repo.as_ref() {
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
        if let Some(profile) = self
            .git
            .identity
            .as_ref()
            .and_then(|identity| find_matching_git_profile(identity, &self.config.git_profiles))
        {
            return profile.label.clone();
        }
        self.git.identity.as_ref().map_or_else(
            || String::from(tr!("git.git_profiles.git_profile")),
            |identity| creso_i18n::library_text(&identity.display_label()).to_owned(),
        )
    }
    pub(crate) fn open_git_profile_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (initial_name, initial_email) =
            initial_git_profile_inputs(self.git.identity.as_ref(), &self.config.git_profiles);
        let label = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("git.git_profiles.profile_label_e_g_work_optional"),
                window,
                cx,
            )
        });
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("user.name")
                .default_value(initial_name)
        });
        let email = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("user.email")
                .default_value(initial_email)
        });
        label.update(cx, |state, cx| state.focus(window, cx));
        self.cancel_theme_preview(window, cx);
        self.modal.active = Some(ActiveModal::GitProfilePicker {
            label_input: label,
            name_input: name,
            email_input: email,
        });
        cx.notify();
    }
    pub(crate) fn git_generate_commit_message_async(
        &mut self,
        repo_root: PathBuf,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            self.set_error(tr!("git.git_profiles.no_git_repository_in_this_project"));
            cx.notify();
            return;
        };
        let Some(provider) = self.chat().resolve_commit_message_provider(cx) else {
            self.set_error(tr!(
                "git.git_profiles.no_agent_available_for_commit_messages"
            ));
            cx.notify();
            return;
        };
        if self.git.ai_commit_gen.is_busy() {
            self.set_info(tr!("git.git_profiles.commit_message_generation_already"));
            cx.notify();
            return;
        }

        self.git.ai_commit_gen = AiCommitGenState::CollectingDiff;
        self.git.ai_commit_gen_repo = Some(repo_root);
        self.set_info(tr!(
            "git.git_profiles.generating_commit_message_with",
            provider = provider.display_name()
        ));
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let diff_result = cx
                .background_executor()
                .spawn(async move { repo.commit_message_diff(AI_COMMIT_DIFF_MAX_CHARS) })
                .await;

            let _ = this.update(cx, |ws, cx| match diff_result {
                Ok(diff) if diff.trim().is_empty() => {
                    ws.git.ai_commit_gen = AiCommitGenState::Idle;
                    ws.git.ai_commit_gen_repo = None;
                    ws.set_error(tr!("git.git_profiles.no_changes_to_summarize_for_a"));
                    cx.notify();
                }
                Ok(diff) => {
                    let prompt = format!(
                        "Write a concise git commit message for the following diff. \
                         The diff below is complete — do not use tools, read other files, \
                         or explore the repository. Reply with ONLY the commit message text \
                         (optional body), no quotes, no markdown fences, no explanation.\n\n{diff}"
                    );
                    let request = EphemeralRequest {
                        provider,
                        model: None,
                        title: tr!("git.git_profiles.commit_message").to_owned(),
                        prompt,
                    };
                    match ws.with_chat(cx, |chat, cx| {
                        chat.spawn_ephemeral_agent_session(request, cx)
                    }) {
                        Ok(local_id) => {
                            ws.git.ai_commit_gen = AiCommitGenState::Running(local_id);
                            ws.set_info(tr!(
                                "git.git_profiles.generating_commit_message_with",
                                provider = provider.display_name()
                            ));
                        }
                        Err(err) => {
                            ws.git.ai_commit_gen = AiCommitGenState::Idle;
                            ws.git.ai_commit_gen_repo = None;
                            ws.set_error(err.text());
                        }
                    }
                    cx.notify();
                }
                Err(err) => {
                    ws.git.ai_commit_gen = AiCommitGenState::Idle;
                    ws.git.ai_commit_gen_repo = None;
                    ws.set_error(tr!("git.git_profiles.failed_to_collect_diff", err));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use creso_core::GitProfile;
    use creso_git::GitIdentity;

    use super::{default_git_profile_label, find_matching_git_profile, initial_git_profile_inputs};

    fn identity(name: &str, email: &str) -> GitIdentity {
        GitIdentity {
            name: name.to_owned(),
            email: email.to_owned(),
        }
    }

    #[test]
    fn matches_saved_profile_ignoring_email_case_and_whitespace() {
        let profiles = vec![GitProfile::new("Work", "Ada Lovelace", "ada@example.com")];
        let matched =
            find_matching_git_profile(&identity(" Ada Lovelace ", "ADA@EXAMPLE.COM"), &profiles);
        assert_eq!(matched.map(|p| p.label.as_str()), Some("Work"));
        assert!(find_matching_git_profile(&identity("Ada Lovelace", ""), &profiles).is_none());
        assert!(
            find_matching_git_profile(&identity("Grace", "grace@example.com"), &profiles).is_none()
        );
    }

    #[test]
    fn derives_unique_default_label_for_active_identity() {
        let id = identity("Ada Lovelace", "ada@work.dev");
        assert_eq!(default_git_profile_label(&id, &[]), "Ada Lovelace");

        let existing = vec![GitProfile::new(
            "ada lovelace",
            "Ada Lovelace",
            "ada@home.dev",
        )];
        assert_eq!(
            default_git_profile_label(&id, &existing),
            "Ada Lovelace (ada@work.dev)"
        );

        let mut both_taken = existing;
        both_taken.push(GitProfile::new(
            "Ada Lovelace (ada@work.dev)",
            "Other",
            "other@work.dev",
        ));
        assert_eq!(
            default_git_profile_label(&id, &both_taken),
            "Ada Lovelace 2"
        );
    }

    #[test]
    fn prefills_unsaved_active_identity_and_clears_when_already_saved() {
        let active = identity(" Ada ", " ada@example.com ");
        assert_eq!(
            initial_git_profile_inputs(Some(&active), &[]),
            (String::from("Ada"), String::from("ada@example.com"))
        );

        let saved = vec![GitProfile::new("Work", "Ada", "ada@example.com")];
        assert_eq!(
            initial_git_profile_inputs(Some(&active), &saved),
            (String::new(), String::new())
        );
        assert_eq!(
            initial_git_profile_inputs(None, &saved),
            (String::new(), String::new())
        );
    }
}
