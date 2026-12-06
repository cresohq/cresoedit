//! The wizard's shortcut style step (Linux only): the usual Ctrl shortcuts, or the macOS layout
//! with the Super key in the role of Cmd.

use creso_core::ShortcutStyle;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, Stateful, StatefulInteractiveElement, Styled,
    div, px,
};

use crate::actions::{KeyStyle, format_binding};
use crate::modals::ActiveModal;
use crate::onboarding::OnboardingStep;
use crate::workspace::CresoWorkspace;

/// The styles in the order the step lists them; the first is the default.
const STYLES: [ShortcutStyle; 2] = [ShortcutStyle::Linux, ShortcutStyle::Macos];

/// One line that shows what `style` means in practice, built from real bindings.
fn style_summary(style: ShortcutStyle) -> String {
    let (keys, note) = match style {
        ShortcutStyle::Linux => (
            KeyStyle::LinuxCtrl,
            "The terminal copies and pastes with Ctrl+Shift+C / Ctrl+Shift+V.",
        ),
        ShortcutStyle::Macos => (
            KeyStyle::LinuxSuper,
            "For Mac keyboards and habits. Your desktop may keep some Super shortcuts for itself.",
        ),
    };
    let label = |binding| format_binding(binding, keys);
    format!(
        "{} saves · {} copies · {} finds a file · {} quits. {note}",
        label("secondary-s"),
        label("secondary-c"),
        label("secondary-t"),
        label("secondary-q"),
    )
}

/// The style `delta` rows away from `current`, clamped to the list (↑/↓ in the step).
fn style_after(current: ShortcutStyle, delta: isize) -> ShortcutStyle {
    let index = STYLES
        .iter()
        .position(|style| *style == current)
        .unwrap_or(0)
        .saturating_add_signed(delta)
        .min(STYLES.len().saturating_sub(1));
    STYLES.get(index).copied().unwrap_or_default()
}

impl CresoWorkspace {
    /// Moves the choice with ↑/↓ during the wizard's shortcut style step.
    pub(crate) fn move_onboarding_shortcut_style(
        &mut self,
        delta: isize,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(
            self.modal.active,
            Some(ActiveModal::Onboarding {
                step: OnboardingStep::Shortcuts,
                ..
            })
        ) {
            self.set_shortcut_style(style_after(self.config.shortcut_style, delta), cx);
        }
    }

    pub(super) fn render_onboarding_shortcuts(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut list = div().flex().flex_col().gap_2();
        for (index, style) in STYLES.into_iter().enumerate() {
            list = list.child(self.onboarding_shortcut_style_row(index, style, cx));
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
                    .child("Choose your shortcuts"),
            )
            .child(
                div().text_sm().text_color(theme.muted_foreground).child(
                    "↑ ↓ or click to choose · change anytime later in Settings → Keybindings.",
                ),
            )
            .child(list)
    }

    fn onboarding_shortcut_style_row(
        &self,
        index: usize,
        style: ShortcutStyle,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let selected = self.config.shortcut_style == style;
        div()
            .id(("onboarding-shortcut-style", index))
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(if selected {
                theme.muted_foreground
            } else {
                theme.border
            })
            .cursor_pointer()
            .bg(if selected {
                theme.sidebar_accent
            } else {
                theme.popover
            })
            .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_shortcut_style(style, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(10.))
                            .rounded_full()
                            .border_1()
                            .border_color(theme.muted_foreground)
                            .when_selected(selected, theme.foreground),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(style.display_name()),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(style_summary(style)),
            )
    }
}

/// Fills the radio dot of the selected row.
trait RadioDot {
    fn when_selected(self, selected: bool, color: gpui_kit::Hsla) -> Self;
}

impl RadioDot for Div {
    fn when_selected(self, selected: bool, color: gpui_kit::Hsla) -> Self {
        if selected {
            self.bg(color).border_color(color)
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use creso_core::ShortcutStyle;

    use super::{STYLES, style_after, style_summary};

    #[test]
    fn linux_is_listed_first_and_is_the_default() {
        assert_eq!(STYLES.first().copied(), Some(ShortcutStyle::default()));
        assert_eq!(ShortcutStyle::default(), ShortcutStyle::Linux);
    }

    #[test]
    fn summaries_show_each_style_s_real_keys() {
        let linux = style_summary(ShortcutStyle::Linux);
        assert!(linux.starts_with("Ctrl+S saves · Ctrl+C copies · Ctrl+T finds a file"));
        assert!(linux.contains("Ctrl+Q quits"));
        assert!(!linux.contains("Super"));
        let mac = style_summary(ShortcutStyle::Macos);
        assert!(mac.starts_with("Super+S saves · Super+C copies · Super+T finds a file"));
        assert!(mac.contains("Super+Q quits"));
    }

    #[test]
    fn arrow_keys_move_between_the_two_styles_without_wrapping() {
        assert_eq!(style_after(ShortcutStyle::Linux, 1), ShortcutStyle::Macos);
        assert_eq!(style_after(ShortcutStyle::Macos, 1), ShortcutStyle::Macos);
        assert_eq!(style_after(ShortcutStyle::Macos, -1), ShortcutStyle::Linux);
        assert_eq!(style_after(ShortcutStyle::Linux, -1), ShortcutStyle::Linux);
        assert_eq!(style_after(ShortcutStyle::Macos, 0), ShortcutStyle::Macos);
    }
}
