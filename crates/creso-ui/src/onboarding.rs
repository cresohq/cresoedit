//! First-run setup wizard: welcome → theme → project → agents/shortcuts → features.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    Stateful, StatefulInteractiveElement, Styled, Window, div, img, px, relative, rems,
};

use crate::app_state;
use crate::assets::APP_ICON_PATH;
use crate::modals::ActiveModal;
use crate::theme::Scheme;
use crate::workspace::CresoWorkspace;

/// Public GitHub repository URL used by the features step star CTA.
pub(crate) const ONBOARDING_GITHUB_URL: &str = "https://github.com/cresohq/cresoedit";

/// Steps shown by the first-run setup wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingStep {
    Welcome,
    Theme,
    Project,
    Agents,
    Features,
}

impl OnboardingStep {
    /// Returns the next step, or `None` when the wizard is finished.
    pub(crate) const fn next(self) -> Option<Self> {
        match self {
            Self::Welcome => Some(Self::Theme),
            Self::Theme => Some(Self::Project),
            Self::Project => Some(Self::Agents),
            Self::Agents => Some(Self::Features),
            Self::Features => None,
        }
    }

    /// 1-based index for the step indicator.
    pub(crate) const fn number(self) -> u8 {
        match self {
            Self::Welcome => 1,
            Self::Theme => 2,
            Self::Project => 3,
            Self::Agents => 4,
            Self::Features => 5,
        }
    }
}

/// Total number of wizard steps (for the step indicator).
pub(crate) const ONBOARDING_STEP_COUNT: u8 = 5;

/// Shortcut rows shown on the Agents step (`keys`, `description`).
pub(crate) const ONBOARDING_SHORTCUTS: &[(&str, &str)] = &[
    ("⌘⇧O", "Open project folder"),
    ("⌘T", "Find file / Quick Open"),
    ("⌘Y", "Toggle terminal"),
    ("⌘B", "Toggle sidebar"),
    ("⌘L", "Agent dock beside code"),
    ("⌘I", "Fullscreen AI workspace"),
    ("⌘⇧K", "Color theme picker"),
    ("⌘,", "Settings"),
];

/// Feature callouts on the final tips step (`title`, `detail`).
pub(crate) const ONBOARDING_FEATURES: &[(&str, &str)] = &[
    (
        "📱 Remote on your phone",
        "Enable Remote Companion in Settings to pair a phone and drive chats or the workspace from elsewhere.",
    ),
    (
        "🎤 Speech & Whisper",
        "Dictate into the agent composer. In Settings → Speech, pick local Whisper for offline transcription.",
    ),
    (
        "⚙️ Explore Settings",
        "Open ⌘, for themes, keybindings, Git profiles, agents, speech, and Remote Companion.",
    ),
    (
        "⭐ Star me on GitHub",
        "If CresoEdit helps your workflow, a star on cresohq/cresoedit means a lot.",
    ),
];

impl CresoWorkspace {
    pub(crate) fn initial_onboarding_modal(
        completed: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<ActiveModal> {
        (!completed).then(|| {
            let focus_handle = cx.focus_handle();
            focus_handle.focus(window, cx);
            ActiveModal::Onboarding {
                step: OnboardingStep::Welcome,
                theme_scroll: ScrollHandle::new(),
                focus_handle,
            }
        })
    }

    /// Focuses the onboarding card when the wizard is open. Returns `true` if focus was claimed.
    pub(crate) fn focus_onboarding_if_open(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(ActiveModal::Onboarding { focus_handle, .. }) = &self.modal.active else {
            return false;
        };
        focus_handle.focus(window, cx);
        true
    }

    pub(crate) fn advance_onboarding(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::Onboarding {
            step, focus_handle, ..
        }) = &self.modal.active
        else {
            return;
        };
        match step.next() {
            Some(next) => {
                let focus_handle = focus_handle.clone();
                focus_handle.focus(window, cx);
                self.modal.active = Some(ActiveModal::Onboarding {
                    step: next,
                    theme_scroll: ScrollHandle::new(),
                    focus_handle,
                });
                cx.notify();
            }
            None => self.complete_onboarding(window, cx),
        }
    }

    pub(crate) fn complete_onboarding(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let was_open = matches!(self.modal.active, Some(ActiveModal::Onboarding { .. }));
        self.config.onboarding_completed = true;
        if was_open {
            self.modal.active = None;
            self.focus_active_editor(window, cx);
        }
        self.persist_config_async(cx);
        cx.notify();
    }

    /// After a project folder is opened during the Project step, move to Agents.
    pub(crate) fn advance_onboarding_after_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(
            self.modal.active,
            Some(ActiveModal::Onboarding {
                step: OnboardingStep::Project,
                ..
            })
        ) {
            self.advance_onboarding(window, cx);
        }
    }

    /// Moves theme selection with ↑/↓ during the onboarding Theme step (live preview).
    pub(crate) fn move_onboarding_theme_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(ActiveModal::Onboarding {
            step: OnboardingStep::Theme,
            ..
        }) = &self.modal.active
        else {
            return;
        };

        let choices = app_state::themes(cx).matching("");
        if choices.is_empty() {
            return;
        }
        let current = choices
            .iter()
            .position(|(id, _)| id.as_str() == self.config.theme_id.as_str())
            .unwrap_or(0);
        let index = if delta == 0 {
            current
        } else {
            current
                .saturating_add_signed(delta)
                .min(choices.len().saturating_sub(1))
        };
        let Some(id) = choices.get(index).map(|(id, _)| (*id).clone()) else {
            return;
        };

        if let Some(ActiveModal::Onboarding { theme_scroll, .. }) = &mut self.modal.active {
            theme_scroll.scroll_to_item(index);
        }
        self.commit_theme(id, window, cx);
        cx.notify();
    }

    pub(crate) fn render_onboarding_modal(&self, cx: &Context<'_, Self>) -> AnyElement {
        let Some(ActiveModal::Onboarding {
            step,
            theme_scroll,
            focus_handle,
        }) = &self.modal.active
        else {
            return div().into_any_element();
        };

        let theme = cx.theme();
        let step = *step;
        let body = match step {
            OnboardingStep::Welcome => self.render_onboarding_welcome(cx).into_any_element(),
            OnboardingStep::Theme => self
                .render_onboarding_theme(theme_scroll, cx)
                .into_any_element(),
            OnboardingStep::Project => Self::render_onboarding_project(cx).into_any_element(),
            OnboardingStep::Agents => Self::render_onboarding_agents(cx).into_any_element(),
            OnboardingStep::Features => Self::render_onboarding_features(cx).into_any_element(),
        };

        div()
            .id("onboarding-card")
            .track_focus(focus_handle)
            .key_context(crate::actions::MODAL_LIST_CONTEXT)
            .w(rems(34.))
            .max_w(relative(0.92))
            .max_h(relative(0.9))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus_onboarding_if_open(window, cx);
                cx.stop_propagation();
            }))
            .child(Self::render_onboarding_header(step, cx))
            .child(body)
            .child(Self::render_onboarding_footer(step, cx))
            .into_any_element()
    }

    fn render_onboarding_header(step: OnboardingStep, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("Step {} of {ONBOARDING_STEP_COUNT}", step.number())),
            )
            .child(
                div()
                    .id("onboarding-skip")
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(muted)
                    .hover(|s| s.text_color(cx.theme().foreground))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.complete_onboarding(window, cx);
                    }))
                    .child("Skip"),
            )
    }

    fn render_onboarding_welcome(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .py_4()
            .child(img(APP_ICON_PATH).size(rems(4.5)).flex_shrink_0())
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(format!("Welcome to {}", self.metadata.name())),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .text_center()
                    .child("Native Mac editing. Your choice of coding agent."),
            )
    }

    fn render_onboarding_theme(&self, scroll: &ScrollHandle, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let catalog = app_state::themes(cx);
        let choices = catalog.matching("");
        let selected = self.config.theme_id.as_str();

        let mut list = div()
            .id("onboarding-theme-list")
            .track_scroll(scroll)
            .overflow_y_scroll()
            .max_h(rems(16.))
            .flex()
            .flex_col()
            .gap_1();

        for (i, (id, entry)) in choices.into_iter().enumerate() {
            list = list.child(Self::onboarding_theme_row(i, id, entry, selected, cx));
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Pick a color theme"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("↑ ↓ to preview · click to select · change anytime later with ⌘⇧K."),
            )
            .child(list)
    }

    fn onboarding_theme_row(
        index: usize,
        id: &str,
        entry: &Scheme,
        selected: &str,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let chosen = id.to_owned();
        let is_selected = id == selected;
        let bg = if is_selected {
            theme.sidebar_accent
        } else {
            theme.popover
        };
        let swatches = entry
            .swatches
            .into_iter()
            .fold(div().flex().gap_0p5(), |row: Div, color| {
                row.child(div().size(px(12.)).rounded_sm().bg(color))
            });

        div()
            .id(("onboarding-theme", index))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(bg)
            .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.commit_theme(chosen.clone(), window, cx);
                cx.notify();
            }))
            .child(swatches)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_sm()
                    .child(entry.config.name.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .rounded_sm()
                    .px_1()
                    .bg(theme.secondary)
                    .text_color(theme.secondary_foreground)
                    .child(if entry.config.mode.is_dark() {
                        "Dark"
                    } else {
                        "Light"
                    }),
            )
    }

    fn render_onboarding_project(cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .py_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Open a project"),
            )
            .child(div().text_sm().text_color(theme.muted_foreground).child(
                "Choose a folder to start editing. You can open another project anytime with ⌘⇧O.",
            ))
            .child(
                div()
                    .id("onboarding-open-folder")
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(theme.primary)
                    .text_sm()
                    .text_color(theme.primary_foreground)
                    .on_click(cx.listener(|_this, _, window, cx| {
                        Self::open_folder_dialog(window, cx);
                    }))
                    .child("Open Project Folder"),
            )
    }

    fn render_onboarding_agents(cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut shortcuts = div().flex().flex_col().gap_1();
        for (keys, label) in ONBOARDING_SHORTCUTS {
            shortcuts = shortcuts.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .min_w(rems(4.))
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(*keys),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(*label),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Agents & shortcuts"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(
                        "Chat with Codex, Cursor, Claude Code, or Antigravity beside your code (⌘L) or take over the workspace (⌘I). Install CLIs from the agent dock or Settings → Agents.",
                    ),
            )
            .child(shortcuts)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        "Customize any shortcut later in Settings → Keybindings (⌘,).",
                    ),
            )
    }

    fn render_onboarding_features(cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let mut list = div().flex().flex_col().gap_2p5();
        for (i, (title, detail)) in ONBOARDING_FEATURES.iter().enumerate() {
            list = list.child(
                div()
                    .id(("onboarding-feature", i))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(*title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(*detail),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Good to know"),
            )
            .child(list)
            .child(
                div()
                    .id("onboarding-github-star")
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(theme.secondary)
                    .text_xs()
                    .text_color(theme.secondary_foreground)
                    .hover(|s| s.bg(cx.theme().secondary_hover))
                    .on_click(|_, _, cx| {
                        cx.open_url(ONBOARDING_GITHUB_URL);
                    })
                    .child("Open cresohq/cresoedit on GitHub"),
            )
    }

    fn render_onboarding_footer(step: OnboardingStep, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let primary_label = match step {
            OnboardingStep::Features => "Get started",
            OnboardingStep::Project => "Skip for now",
            _ => "Continue",
        };

        div()
            .flex()
            .flex_row()
            .justify_end()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("onboarding-primary")
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(theme.primary)
                    .text_sm()
                    .text_color(theme.primary_foreground)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.advance_onboarding(window, cx);
                    }))
                    .child(primary_label),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ONBOARDING_FEATURES, ONBOARDING_GITHUB_URL, ONBOARDING_SHORTCUTS, ONBOARDING_STEP_COUNT,
        OnboardingStep,
    };

    #[test]
    fn steps_advance_in_order_then_finish() {
        assert_eq!(OnboardingStep::Welcome.next(), Some(OnboardingStep::Theme));
        assert_eq!(OnboardingStep::Theme.next(), Some(OnboardingStep::Project));
        assert_eq!(OnboardingStep::Project.next(), Some(OnboardingStep::Agents));
        assert_eq!(
            OnboardingStep::Agents.next(),
            Some(OnboardingStep::Features)
        );
        assert_eq!(OnboardingStep::Features.next(), None);
        assert_eq!(OnboardingStep::Welcome.number(), 1);
        assert_eq!(OnboardingStep::Features.number(), ONBOARDING_STEP_COUNT);
    }

    #[test]
    fn shortcut_list_covers_core_actions() {
        assert!(ONBOARDING_SHORTCUTS.len() >= 6);
        let keys: Vec<&str> = ONBOARDING_SHORTCUTS.iter().map(|(k, _)| *k).collect();
        assert!(keys.contains(&"⌘L"));
        assert!(keys.contains(&"⌘I"));
        assert!(keys.contains(&"⌘⇧O"));
        assert!(keys.contains(&"⌘,"));
    }

    #[test]
    fn features_cover_speech_settings_remote_and_github() {
        assert_eq!(ONBOARDING_FEATURES.len(), 4);
        assert!(
            ONBOARDING_FEATURES
                .first()
                .is_some_and(|(title, _)| title.contains("Remote"))
        );
        let blob: String = ONBOARDING_FEATURES
            .iter()
            .flat_map(|(t, d)| [*t, *d])
            .collect::<Vec<_>>()
            .join(" ");
        assert!(blob.contains("Whisper"));
        assert!(blob.contains("Settings"));
        assert!(blob.contains("Star me"));
        assert!(blob.contains('🎤'));
        assert!(blob.contains('📱'));
        assert!(ONBOARDING_GITHUB_URL.contains("cresohq/cresoedit"));
    }
}
