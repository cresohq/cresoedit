//! Native bug-report composer and optional diagnostic collection.

use creso_core::bug_report;
use creso_kit::component::{
    ActiveTheme as _, Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Textarea, TextareaState},
};
use creso_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement, Render, StatefulInteractiveElement as _, Styled, Window, div,
};

use crate::actions::ReportBug;
use crate::app_state::{AppState, open_new_empty_window};

const NEW_ISSUE_URL: &str = "https://github.com/cresohq/cresoedit/issues/new";

pub(crate) fn register(cx: &mut App) {
    // Fallback when no editor window is focused (e.g. menu with zero windows).
    // Prefer the workspace `ReportBug` handler: menu dispatch already holds the
    // active window update, so a nested `window.update` here fails silently.
    cx.on_action(|_: &ReportBug, cx| {
        if cx.global::<AppState>().windows.is_empty() {
            open_new_empty_window(cx);
        }
        cx.defer(|cx| {
            let window = cx.active_window().or_else(|| {
                cx.global::<AppState>()
                    .windows
                    .last()
                    .map(|window| window.handle)
            });
            if let Some(window) = window {
                let _ = window.update(cx, |_, window, cx| open(false, window, cx));
            }
        });
    });
}

pub(crate) fn crash_link(color: Hsla, cx: &App) -> impl IntoElement {
    let hover = cx.theme().secondary_hover;
    div()
        .id("report-crash")
        .px_1p5()
        .rounded_sm()
        .text_color(color)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(|_, window, cx| open(true, window, cx))
        .child(tr!("app.bug_report.report_a_crash_2"))
}

pub(crate) fn open(include_crash: bool, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }

    let text = cx.new(|cx| TextareaState::new(window, cx).default_value(bug_report::draft()));
    let form = cx.new(|_| BugReport {
        text: text.clone(),
        include_crash,
        diagnostics: Diagnostics::Available,
        copied: false,
    });
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .centered()
            .w((window.rem_size() * 40.0).min(window.viewport_size().width * 0.94))
            .overlay_closable(false)
            .title(if include_crash {
                tr!("app.bug_report.report_a_crash")
            } else {
                tr!("app.bug_report.report_a_bug")
            })
            .child(form.clone())
    });
    text.update(cx, |input, cx| input.focus(window, cx));
}

#[derive(PartialEq, Eq)]
enum Diagnostics {
    Available,
    Loading,
    Added,
    Empty,
}

struct BugReport {
    text: Entity<TextareaState>,
    include_crash: bool,
    diagnostics: Diagnostics,
    copied: bool,
}

impl BugReport {
    fn add_diagnostics(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.diagnostics = Diagnostics::Loading;
        cx.notify();
        let include_crash = self.include_crash;
        let task = cx
            .background_executor()
            .spawn(async move { bug_report::diagnostics(include_crash) });
        cx.spawn_in(window, async move |this, cx| {
            let diagnostics = task.await;
            let _ = this.update_in(cx, |form, window, cx| {
                if let Some(diagnostics) = diagnostics {
                    let draft = form.text.read(cx).value();
                    let updated = format!("{}\n\n{diagnostics}", draft.trim_end());
                    form.text
                        .update(cx, |input, cx| input.set_value(updated, window, cx));
                    form.diagnostics = Diagnostics::Added;
                    form.copied = false;
                } else {
                    form.diagnostics = Diagnostics::Empty;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy(&mut self, cx: &mut Context<'_, Self>) {
        let report = self.text.read(cx).value().to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(report));
        self.copied = true;
        cx.notify();
    }
}

impl Render for BugReport {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("BugReport");
        let muted = cx.theme().muted_foreground;
        let diagnostic_label = match self.diagnostics {
            Diagnostics::Available => tr!("app.bug_report.add_diagnostics"),
            Diagnostics::Loading => tr!("app.bug_report.reading_logs"),
            Diagnostics::Added => tr!("app.bug_report.diagnostics_added"),
            Diagnostics::Empty => tr!("app.bug_report.no_diagnostics_found"),
        };
        let instructions = if self.copied {
            tr!("app.bug_report.report_copied_paste_it_into_the")
        } else {
            tr!("app.bug_report.edit_your_report_below_and_review")
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(instructions))
            .child(
                Textarea::new(&self.text)
                    .aria_label(tr!("app.bug_report.bug_report"))
                    .h((window.rem_size() * 19.0).min(window.viewport_size().height * 0.45)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("bug-report-diagnostics")
                            .outline()
                            .label(diagnostic_label)
                            .disabled(self.diagnostics != Diagnostics::Available)
                            .on_click(cx.listener(|form, _, window, cx| {
                                form.add_diagnostics(window, cx);
                            })),
                    )
                    .child(
                        Button::new("bug-report-copy")
                            .primary()
                            .label(tr!("app.bug_report.copy_report"))
                            .on_click(cx.listener(|form, _, _, cx| form.copy(cx))),
                    )
                    .child(
                        Button::new("bug-report-github")
                            .outline()
                            .label(tr!("app.bug_report.open_github_issue"))
                            .on_click(|_, _, cx| cx.open_url(NEW_ISSUE_URL)),
                    ),
            )
    }
}
