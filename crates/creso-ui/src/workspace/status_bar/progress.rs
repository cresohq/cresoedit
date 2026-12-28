//! Progress of running extension requests in the status bar, each with a cancel button.

use creso_extensions::session::{Progress, SessionKey};
use creso_kit::component::ActiveTheme;
use creso_kit::{
    Context, Div, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div,
};

use super::StatusBarView;

/// Items shown before the rest is summed up as `+N`.
const SHOWN: usize = 2;

/// One progress item as the status bar draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProgressLine {
    key: SessionKey,
    request: u64,
    label: SharedString,
    cancellable: bool,
}

impl ProgressLine {
    pub(crate) fn new(key: &SessionKey, progress: &Progress) -> Self {
        let title = &progress.title;
        let label = progress.percent.map_or_else(
            || format!("{title}…"),
            |percent| format!("{title} {percent}%"),
        );
        Self {
            key: key.clone(),
            request: progress.request,
            label: label.into(),
            cancellable: progress.cancellable,
        }
    }
}

impl StatusBarView {
    /// Replaces the progress items; notifies only this view and only on a change.
    pub(crate) fn set_extension_progress(
        &mut self,
        lines: Vec<ProgressLine>,
        cx: &mut Context<'_, Self>,
    ) {
        if self.progress != lines {
            self.progress = lines;
            cx.notify();
        }
    }

    pub(super) fn render_extension_progress(&self, cx: &Context<'_, Self>) -> Option<Div> {
        if self.progress.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let hover = theme.secondary_hover;
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_shrink_0();
        for (index, line) in self.progress.iter().take(SHOWN).enumerate() {
            let mut item = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .text_color(theme.foreground)
                .child(div().whitespace_nowrap().child(line.label.clone()));
            if line.cancellable {
                let (key, request) = (line.key.clone(), line.request);
                item = item.child(
                    div()
                        .id(("extension-progress-cancel", index))
                        .px_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_color(theme.muted_foreground)
                        .hover(move |style| style.bg(hover))
                        .on_click(self.listener(move |ws, _, _, _| {
                            crate::workspace::extensions::dialogs::cancel_progress(
                                ws, &key, request,
                            );
                        }))
                        .child("×"),
                );
            }
            row = row.child(item);
        }
        let rest = self.progress.len().saturating_sub(SHOWN);
        if rest > 0 {
            row = row.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(format!("+{rest}")),
            );
        }
        Some(row)
    }
}
