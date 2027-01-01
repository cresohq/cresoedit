//! Run document formatting off the UI thread and apply it as one editor edit. Format Document and
//! Format on save share this path; the decisions live in [`policy`].

mod install_modal;
mod policy;
mod trust_modal;

use std::path::PathBuf;
use std::pin::pin;

use futures_util::future::{Either, select};

use creso_core::formatter::choice::{FormatterPick, pick_formatter};
use creso_core::formatter::{
    FormatError, LocalFormatterChoices, format_document_within, formatter_tool,
};
use creso_core::{Document, DocumentId, LanguageId, Rope, TextEdit, compute_minimal_edit};
use creso_kit::component::input::{EditorState, RopeExt as _};
use creso_kit::{Context, Entity, Focusable as _, Window};

pub(crate) use self::install_modal::{
    cancel_formatter_install, remember_formatter_install_choice, reset_formatter_prompts,
};
use self::policy::{
    FormatMessage, FormatProblem, FormatResult, InstallPrompt, asks_about_local_tool,
    check_formatter, install_prompt, language_extension_filter, language_missing_message,
    merge_trigger, plan_outcome,
};
pub(super) use self::policy::{FormatTrigger, SaveFormatNotes, SaveNote, saved_message};
pub(crate) use self::trust_modal::{LocalFormatterPrompt, render_local_formatter_card};
use self::trust_modal::{LocalToolRequest, open_local_formatter_prompt};
use super::{CresoWorkspace, StatusLevel, StatusNotice};
use crate::actions::FormatDocument;
use crate::language_tools::{
    self,
    formatting::{ExtensionFormatter, FormatInput},
};
use crate::user_error::ErrorDomain;

/// Formatter output for a snapshot: the tool that ran and the edit (`None` when the text is
/// already formatted).
type FormatterOutput = Result<(&'static str, Option<TextEdit>), FormatError>;

/// The buffer state a formatter run started from.
struct FormatRun {
    doc_id: DocumentId,
    editor: Entity<EditorState>,
    language: LanguageId,
    path: Option<PathBuf>,
    snapshot: Rope,
    tool: &'static str,
    /// The user's choices about running projects' own formatters.
    local_tools: LocalFormatterChoices,
    /// The request that started the run (later requests merge into the slot's trigger).
    requested: FormatTrigger,
}

/// A finished (or not started) formatter run, ready for [`plan_outcome`].
struct FinishedFormat {
    doc_id: DocumentId,
    language: LanguageId,
    trigger: FormatTrigger,
    result: FormatResult,
    active: bool,
    edit: Option<TextEdit>,
    error: Option<FormatError>,
}

impl CresoWorkspace {
    pub(super) fn on_format_document(
        &mut self,
        _: &FormatDocument,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.modal.active.is_some() {
            return;
        }
        let Some(doc_id) = self.active_focused_document().map(Document::id) else {
            return;
        };
        let focused = self
            .editors
            .get(&doc_id)
            .is_some_and(|slot| slot.state.read(cx).focus_handle(cx).is_focused(window));
        if focused {
            self.start_format(doc_id, FormatTrigger::Manual, window, cx);
        }
    }

    /// Saves after a user action (⌘S, Save & Close). Formats first when Format on save is on,
    /// then applies the `.editorconfig` save rules. Autosave calls [`Self::save_document`]
    /// directly and does neither.
    pub(super) fn save_document_explicit(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(view) = self.extensions.custom_editors.view(doc_id)
            && view.update(cx, |view, _| view.defer_text_save(close_after))
        {
            return;
        }
        self.saves.cancel_pending(doc_id);
        self.saves.read_only.retry(doc_id);
        let formats = self.config.format_on_save
            && self.editors.contains_key(&doc_id)
            && !self.extensions.has_document(doc_id)
            && !self.markdown_previews.contains_key(&doc_id);
        if formats {
            self.start_format(doc_id, FormatTrigger::Save { close_after }, window, cx);
        } else {
            self.save_with_editorconfig_rules(doc_id, close_after, window, cx);
        }
    }

    pub(crate) fn toggle_format_on_save(&mut self, cx: &mut Context<'_, Self>) {
        self.config.format_on_save = !self.config.format_on_save;
        self.persist_switch(
            self.config.format_on_save,
            tr!("workspace.formatting.format_on_save_on"),
            tr!("workspace.formatting.format_on_save_off"),
            cx,
        );
    }

    /// Takes the format-on-save note for the save of `doc_id` that is completing now.
    pub(super) fn take_save_format_note(&mut self, doc_id: DocumentId) -> Option<SaveNote> {
        self.editors
            .get_mut(&doc_id)
            .and_then(|slot| slot.save_format_notes.take_pending())
    }

    fn start_format(
        &mut self,
        doc_id: DocumentId,
        trigger: FormatTrigger,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        let (language, path) = (doc.language(), doc.path().map(ToOwned::to_owned));
        let installed = self.language_installed(language);
        let active = self.active_focused_document().map(Document::id) == Some(doc_id);
        let project_root = self
            .explorer
            .tree
            .as_ref()
            .map(|index| index.root_path.clone());
        if let Some(slot) = self.editors.get_mut(&doc_id)
            && let Some(running) = slot.formatting
        {
            slot.formatting = Some(merge_trigger(running, trigger));
            return;
        }
        let extension = self.extension_formatter(doc_id, language);
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        let checked = match &extension {
            Ok(Some(formatter)) => Ok(formatter.name),
            Err(problem) => Err(*problem),
            Ok(None) => check_formatter(language, installed),
        };
        let tool = match checked {
            Ok(tool) => tool,
            Err(problem) => {
                let error = match problem {
                    FormatProblem::Unsupported(name) => Some(FormatError::Unsupported(name)),
                    FormatProblem::AddonMissing(_)
                    | FormatProblem::Choose(_)
                    | FormatProblem::Tool { .. } => None,
                };
                let finished = FinishedFormat {
                    doc_id,
                    language,
                    trigger,
                    result: FormatResult::Failed(problem),
                    active,
                    edit: None,
                    error,
                };
                self.complete_format(finished, window, cx);
                return;
            }
        };
        slot.formatting = Some(trigger);
        let run = FormatRun {
            doc_id,
            editor: slot.state.clone(),
            language,
            path,
            snapshot: slot.state.read(cx).text().clone(),
            tool,
            local_tools: self.config.local_formatters.clone(),
            requested: trigger,
        };
        if let Ok(Some(formatter)) = extension {
            self.start_extension_format(run, formatter, window, cx);
            return;
        }
        let timeout = trigger.timeout();

        cx.spawn_in(window, async move |this, cx| {
            let (run, output) = cx
                .background_executor()
                .spawn(async move {
                    let source = run.snapshot.to_string();
                    let output = format_document_within(
                        run.language,
                        run.path.as_deref(),
                        project_root.as_deref(),
                        &run.local_tools,
                        &source,
                        timeout,
                    )
                    .map(|formatted| {
                        (
                            formatted.tool,
                            compute_minimal_edit(&source, &formatted.text),
                        )
                    });
                    (run, output)
                })
                .await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                workspace.finish_format(&run, output, window, cx);
            });
        })
        .detach();
    }

    /// The extension formatter picked for `doc_id`, `None` for the built-in formatter, or the
    /// problem when several extensions format the file and none was picked.
    fn extension_formatter(
        &self,
        doc_id: DocumentId,
        language: LanguageId,
    ) -> Result<Option<ExtensionFormatter>, FormatProblem> {
        let mut formatters = language_tools::formatting::formatters(self, doc_id);
        if formatters.is_empty() {
            return Ok(None);
        }
        let picked = self
            .config
            .formatters
            .get(language.syntax_key())
            .map(String::as_str);
        let ids: Vec<&str> = formatters
            .iter()
            .map(|formatter| formatter.id.as_str())
            .collect();
        match pick_formatter(formatter_tool(language).is_some(), &ids, picked) {
            FormatterPick::Extension(index) if index < formatters.len() => {
                Ok(Some(formatters.swap_remove(index)))
            }
            FormatterPick::Ambiguous => Err(FormatProblem::Choose(language.display_name())),
            _ => Ok(None),
        }
    }

    /// Formats with an extension; the result goes through [`Self::finish_format`] like the
    /// built-in formatters', with the same revision check.
    fn start_extension_format(
        &mut self,
        run: FormatRun,
        formatter: ExtensionFormatter,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let tab = run.editor.read(cx).indent_tab_size();
        let input = FormatInput {
            path: run
                .path
                .as_ref()
                .map_or_else(String::new, |path| path.to_string_lossy().into_owned()),
            language: run.language.syntax_key(),
            text: run.snapshot.clone(),
            tab_size: tab.tab_size,
            hard_tabs: tab.hard_tabs,
            deadline: run.requested.timeout(),
        };
        let timeout = run.requested.timeout();
        let reply = language_tools::formatting::send(self, run.doc_id, formatter, input, cx);
        cx.spawn_in(window, async move |this, cx| {
            let stopped = || Err(tr!("workspace.formatting.the_extension_stopped").to_owned());
            // The extension's queue may still be busy with an earlier request: never wait
            // longer than an external formatter would. Dropping the reply skips the request.
            let timer = cx.background_executor().timer(timeout);
            let answer = match reply {
                Some(reply) => match select(pin!(reply.recv()), timer).await {
                    Either::Left((answer, _)) => answer.unwrap_or_else(|_| stopped()),
                    Either::Right(_) => Err(tr!("workspace.formatting.timed_out").to_owned()),
                },
                None => stopped(),
            };
            let (run, output) = cx
                .background_executor()
                .spawn(async move {
                    let tool = run.tool;
                    let output = answer
                        .map_err(|message| FormatError::Failed { tool, message })
                        .map(|text| {
                            let edit = text.and_then(|new| {
                                compute_minimal_edit(&run.snapshot.to_string(), &new)
                            });
                            (tool, edit)
                        });
                    (run, output)
                })
                .await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                workspace.finish_format(&run, output, window, cx);
            });
        })
        .detach();
    }

    fn finish_format(
        &mut self,
        run: &FormatRun,
        output: FormatterOutput,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let doc_id = run.doc_id;
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        if slot.state != run.editor {
            // The editor was replaced while the formatter ran: still honor the save.
            if let FormatTrigger::Save { close_after } = run.requested {
                self.save_document(doc_id, close_after, window, cx);
            }
            return;
        }
        let Some(trigger) = slot.formatting.take() else {
            return;
        };
        let unchanged =
            self.tabs.document(doc_id).is_some_and(|doc| {
                doc.language() == run.language && doc.path() == run.path.as_deref()
            }) && run.editor.read(cx).text() == &run.snapshot;
        let active = self.active_focused_document().map(Document::id) == Some(doc_id);
        let (result, edit, error) = match output {
            _ if !unchanged => (FormatResult::BufferChanged, None, None),
            Ok((tool, Some(edit))) => (FormatResult::Edit(tool), Some(edit), None),
            Ok((tool, None)) => (FormatResult::AlreadyFormatted(tool), None, None),
            Err(error) => (
                FormatResult::Failed(FormatProblem::from_error(&error, run.tool)),
                None,
                Some(error),
            ),
        };
        let finished = FinishedFormat {
            doc_id,
            language: run.language,
            trigger,
            result,
            active,
            edit,
            error,
        };
        self.complete_format(finished, window, cx);
    }

    fn complete_format(
        &mut self,
        finished: FinishedFormat,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let FinishedFormat {
            doc_id,
            language,
            trigger,
            result,
            active,
            edit,
            error,
        } = finished;
        let outcome = plan_outcome(trigger, result, active);
        let prompt = install_prompt(
            trigger,
            result,
            active,
            &self.config.formatter_prompts_dismissed,
        );
        // Another modal stays open: then Format Document reports the error as before.
        let prompt_tool = match prompt {
            InstallPrompt::Show {
                tool,
                offer_dismiss,
            } if self.modal.active.is_none() => Some((tool, offer_dismiss)),
            _ => None,
        };
        let new_note = self
            .editors
            .get(&doc_id)
            .is_some_and(|slot| slot.save_format_notes.is_new(result));
        let trust_request = match &error {
            Some(FormatError::LocalToolNotAllowed {
                tool,
                kind,
                path,
                scope,
            }) if asks_about_local_tool(trigger, active, new_note)
                && self.modal.active.is_none() =>
            {
                Some(LocalToolRequest {
                    tool,
                    kind: *kind,
                    path: path.clone(),
                    scope: scope.clone(),
                })
            }
            _ => None,
        };
        if outcome.apply_edit
            && let Some(edit) = edit
            && let Some(editor) = self.editors.get(&doc_id).map(|slot| slot.state.clone())
        {
            apply_edit_keeping_selection(&editor, edit, window, cx);
        }
        match outcome.message {
            FormatMessage::None => {}
            FormatMessage::Info(message) => self.set_format_info(message),
            FormatMessage::LanguageMissing(language) => self.set_language_hint(language),
            // The install modal says that the tool is missing; the trust modal asks about it.
            FormatMessage::Error if prompt_tool.is_some() || trust_request.is_some() => {}
            FormatMessage::Error => {
                if let Some(error) = error {
                    self.report_error(ErrorDomain::Io, &error);
                }
            }
        }
        if let Some(close_after) = outcome.save {
            if let Some(slot) = self.editors.get_mut(&doc_id) {
                if prompt == InstallPrompt::Quiet {
                    slot.save_format_notes.take_pending();
                } else {
                    slot.save_format_notes.record(result);
                }
            }
            self.save_after_format(doc_id, close_after, window, cx);
        }
        if let Some(tool) = prompt_tool {
            install_modal::open_formatter_install(
                self,
                doc_id,
                trigger,
                tool,
                language.display_name(),
                window,
                cx,
            );
        }
        if let Some(request) = trust_request {
            open_local_formatter_prompt(self, doc_id, trigger, request, window, cx);
        }
        cx.notify();
    }

    /// Format Document's hint for a missing language extension, with a link to it. Like
    /// [`Self::set_format_info`], it does not replace a held notice.
    fn set_language_hint(&mut self, language: LanguageId) {
        if super::status_bar::hold::is_held(
            self.status.notice_held_until,
            std::time::Instant::now(),
        ) {
            return;
        }
        self.status.notice = Some(StatusNotice {
            level: StatusLevel::LanguageHint(language),
            message: language_missing_message(language),
        });
        self.status.notice_held_until = None;
    }

    fn save_after_format(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        // The editor reports the formatting edit after this update; adopt the text now so the
        // save writes the formatted buffer.
        self.adopt_editor_text(doc_id, cx);
        if self.saves.running.contains(&doc_id) && self.config.autosave && !close_after {
            // An autosave is still writing: it saves the newer text when it finishes.
            self.saves.resave_needed.insert(doc_id);
            return;
        }
        self.save_with_editorconfig_rules(doc_id, close_after, window, cx);
    }
}

/// Replaces `edit.byte_range` as one undo step and restores the selection by line and column.
fn apply_edit_keeping_selection(
    editor: &Entity<EditorState>,
    edit: TextEdit,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    editor.update(cx, |editor, cx| {
        replace_preserving_selection(editor, edit, window, cx);
    });
}

/// Applies `edit` as one undo step and restores the selection at the same line and column.
pub(in crate::workspace) fn replace_preserving_selection(
    editor: &mut EditorState,
    edit: TextEdit,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    let selection = editor.selected_range();
    let start = editor.text().offset_to_position(selection.start);
    let end = editor.text().offset_to_position(selection.end);
    let reversed = editor.is_selection_reversed();
    editor.set_selected_range(edit.byte_range, cx);
    editor.replace(edit.replacement, window, cx);
    let start = editor.text().position_to_offset(&start);
    let end = editor.text().position_to_offset(&end);
    editor.set_selected_range_with_direction(start..end, reversed, cx);
}

/// Opens Settings → Languages at the language the missing-language hint names.
pub(crate) fn show_language_extension(
    ws: &mut CresoWorkspace,
    language: LanguageId,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.status.notice_held_until = None;
    ws.status.notice = None;
    crate::workspace::extension_pages::show_language(
        ws,
        &language_extension_filter(language),
        window,
        cx,
    );
}
