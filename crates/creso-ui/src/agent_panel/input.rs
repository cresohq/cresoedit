//! Prompt composer, context attachments, and queued prompts.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_agents::{
    AgentRunState, AttachedImage, ContextAttachment, LocalSessionId, MAX_CLIPBOARD_IMAGE_BYTES,
};
use creso_core::{DocumentId, copy_line};
use gpui_kit::component::input::{InlineTokenError, InlineTokenSpan, InputEvent, TextareaState};
use gpui_kit::{AppContext, ClipboardEntry, ClipboardItem, Context, Entity, Subscription, Window};

use super::inline_attachments::{
    build_input_content_from_attachments, extract_prompt_with_inline_attachments,
    inline_insert_padding, inline_token_for_attachment, large_paste_attachment,
    next_inline_token_id, normalize_newlines, prefers_plain_text_paste,
};
use super::{AgentPanelState, SessionViewUi};
use crate::agent_registry::AgentRegistry;
use crate::clipboard::{clipboard_paths, read_clipboard};
use crate::workspace::CresoWorkspace;

/// A copied editor selection that can be pasted as a context attachment.
#[derive(Debug, Clone)]
pub(super) struct CapturedEditorCopy {
    text: String,
    attachment: ContextAttachment,
}

impl AgentPanelState {
    pub(super) fn new_agent_prompt_input(
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> (Entity<TextareaState>, Subscription) {
        let prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder("Ask the agent… Type / for skills")
        });
        let prompt_sub = cx.subscribe_in(
            &prompt_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    if this
                        .agents
                        .expanded_skill_draft
                        .as_ref()
                        .is_some_and(|(_, expanded)| *expanded != input.read(cx).value())
                    {
                        this.agents.expanded_skill_draft = None;
                    }
                    if this.agents.skill_command_error.take().is_some() {
                        cx.notify();
                    }
                }
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    }
                ) && let Some(active_id) = this.active_agent_session_id(cx)
                {
                    this.send_agent_prompt(active_id, window, cx);
                }
            },
        );
        (prompt_input, prompt_sub)
    }
}

impl CresoWorkspace {
    /// Focuses the agent prompt composer immediately so the user can type without an extra click.
    pub(crate) fn focus_agent_prompt_input(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.agents
            .prompt_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    /// Attaches one or more workspace/Finder file paths (e.g. from drag-and-drop) to the active agent.
    pub(crate) fn attach_dropped_paths_to_agent(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        if self.active_agent_session_id(cx).is_none()
            && let Some(provider) = self.default_chat_provider(cx)
        {
            self.spawn_agent_session(provider, window, cx);
        }
        let mut seen = HashSet::new();
        let mut added = 0_usize;
        for path in paths {
            if !seen.insert(path.clone()) {
                continue;
            }
            let label = path
                .file_name()
                .and_then(|n| n.to_str())
                .map_or_else(|| path.display().to_string(), ToOwned::to_owned);
            let chip = ContextAttachment {
                label,
                path,
                line_range: None,
                snippet: None,
                image: None,
                prompt_skill: false,
                inline_range: None,
            };
            self.insert_inline_attachment(chip, window, cx);
            added = added.saturating_add(1);
        }
        if added > 0 {
            self.set_info(if added == 1 {
                String::from("Attached file to agent prompt.")
            } else {
                format!("Attached {added} files to agent prompt.")
            });
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// Attaches an editor tab dragged onto the agent panel as a context chip.
    pub(crate) fn attach_dropped_tab_to_agent(
        &mut self,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        let path = doc
            .path()
            .map_or_else(|| PathBuf::from(doc.display_name()), Path::to_path_buf);
        self.attach_dropped_paths_to_agent(vec![path], window, cx);
    }

    /// Intercepts `Copy` (`⌘C` / Edit → Copy) during the capture phase on code editors.
    ///
    /// When text is selected, propagates normally to `gpui-kit`'s built-in selection copy and
    /// records multi-line selections so pasting into the agent composer attaches a
    /// `file:start-end` context chip like `⌘⇧L`.
    ///
    /// When nothing is selected, copies the entire active line onto the clipboard (matching
    /// empty-selection `⌘X`) and stops propagation so `InputState::copy` does not overwrite
    /// the clipboard with an empty string.
    pub(crate) fn capture_editor_copy(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        let Some(slot) = self.editors.get(&doc_id) else {
            cx.propagate();
            return;
        };
        if !slot.state.read(cx).selected_range().is_empty() {
            cx.propagate();
            self.agents.last_editor_copy = self.extract_multiline_editor_copy(doc_id, cx);
            return;
        }

        let copied = {
            let editor = slot.state.read(cx);
            let cursor = editor.selected_range().start;
            copy_line(editor.value().as_ref(), cursor)
        };
        if let Some(line) = copied {
            self.agents.last_editor_copy = None;
            cx.write_to_clipboard(ClipboardItem::new_string(line));
            cx.notify();
        }
    }

    fn extract_multiline_editor_copy(
        &self,
        doc_id: DocumentId,
        cx: &Context<'_, Self>,
    ) -> Option<CapturedEditorCopy> {
        let doc = self.tabs.document(doc_id)?;
        let slot = self.editors.get(&doc_id)?;
        let state = slot.state.read(cx);
        let text = state.value();
        let (line_range, excerpt) = selected_lines(text.as_ref(), state.selected_range())?;
        let excerpt = excerpt.filter(|text| text.contains('\n'))?;
        let (start_line, end_line) = line_range;
        let display = doc.display_name();
        let path = doc
            .path()
            .map_or_else(|| PathBuf::from(&display), Path::to_path_buf);
        Some(CapturedEditorCopy {
            text: excerpt.to_owned(),
            attachment: ContextAttachment {
                label: format!("{display}:{start_line}-{end_line}"),
                path,
                line_range: Some((start_line, end_line)),
                snippet: Some(excerpt.to_owned()),
                image: None,
                prompt_skill: false,
                inline_range: None,
            },
        })
    }

    pub(super) fn paste_agent_clipboard(
        &mut self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // The textarea handles plain text, including ⌘⇧V and Ctrl+⇧V, as a normal paste.
        if !prefers_plain_text_paste(window.modifiers().shift)
            && let Some(item) = read_clipboard(cx)
            && self.try_paste_agent_attachment(local_id, &item, window, cx)
        {
            cx.stop_propagation();
        }
    }

    fn try_paste_agent_attachment(
        &mut self,
        local_id: LocalSessionId,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let paths = clipboard_paths(item).cloned().collect::<Vec<_>>();
        if !paths.is_empty() {
            self.attach_dropped_paths_to_agent(paths, window, cx);
            return true;
        }

        let Some(image) = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image),
            _ => None,
        }) else {
            if self.try_paste_editor_snippet_to_agent(item, window, cx) {
                return true;
            }
            return self.try_paste_large_text_as_attachment(item, window, cx);
        };
        let Some((supports_images, chat_id)) = self
            .agent_session(local_id, cx)
            .map(|s| (s.supports_images, s.chat_id.clone()))
        else {
            return false;
        };
        if supports_images == Some(false) {
            self.set_error("This agent does not accept image attachments.");
            cx.notify();
            return true;
        }
        if image.bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
            self.set_error("Clipboard images must be 12 MiB or smaller.");
            cx.notify();
            return true;
        }
        let paste_id = self.agents.image_paste_seq;
        self.agents.image_paste_seq += 1;
        let cwd = self.bound_agent_cwd();
        AgentRegistry::with_session_mut(&cwd, local_id, false, cx, |s| {
            s.pending_image_pastes.insert(paste_id);
        });
        let image = image.bytes.clone();
        cx.spawn(async move |workspace, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move { AttachedImage::from_bytes(&image) })
                .await;
            let _ = workspace.update(cx, |this, cx| {
                let Some(target_id) = this
                    .agent_runtime(cx)
                    .and_then(|rt| rt.session_by_chat_id(&chat_id))
                    .map(|s| s.local_id)
                else {
                    return;
                };
                let mut err_to_report = None;
                // Already inside `workspace.update`; notify via `cx.notify` below
                // instead of `with_session_mut(..., notify: true)`.
                AgentRegistry::with_session_mut(&cwd, target_id, false, cx, |s| {
                    if !s.pending_image_pastes.remove(&paste_id) {
                        return;
                    }
                    match decoded {
                        Ok(image) => {
                            let next = s
                                .attachments
                                .iter()
                                .filter(|chip| chip.image.is_some())
                                .count()
                                + 1;
                            s.attachments.push(ContextAttachment {
                                label: format!("Screenshot {next}"),
                                path: PathBuf::new(),
                                line_range: None,
                                snippet: None,
                                image: Some(image),
                                prompt_skill: false,
                                inline_range: None,
                            });
                        }
                        Err(err) => err_to_report = Some(err),
                    }
                });
                if let Some(err) = err_to_report {
                    this.report_error(crate::user_error::ErrorDomain::Agent, &err);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    /// Intercepts `⌘V` / `Ctrl+V` in the agent prompt composer: if the clipboard matches a
    /// multi-line code selection copied from a CresoEdit editor, attaches it as a context chip
    /// instead of pasting raw lines into the input box.
    ///
    /// `⌘⇧V` / `Ctrl+⇧V` bypasses this path (see [`Self::paste_agent_clipboard`]) so the
    /// textarea inserts the plain clipboard text.
    pub(crate) fn try_paste_editor_snippet_to_agent(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(pasted) = item.text() else {
            return false;
        };
        let Some(captured) = self.agents.last_editor_copy.clone() else {
            return false;
        };
        if normalize_newlines(&pasted) != normalize_newlines(&captured.text) {
            return false;
        }
        if self.active_agent_session_id(cx).is_none()
            && let Some(provider) = self.default_chat_provider(cx)
        {
            self.spawn_agent_session(provider, window, cx);
        }
        if self.active_agent_session_id(cx).is_some() {
            let label = captured.attachment.label.clone();
            self.insert_inline_attachment(captured.attachment, window, cx);
            self.set_info(format!("Attached {label} to agent prompt."));
            return true;
        }
        false
    }

    /// Turns long clipboard text pastes into an inline context chip instead of flooding the prompt.
    ///
    /// Pastes with more than [`super::inline_attachments::LARGE_PASTE_LINE_THRESHOLD`] lines become an attachment labeled from
    /// the first word of the text (e.g. `@error (52 lines)`). Shorter pastes still go into the
    /// composer. `⌘⇧V` / `Ctrl+⇧V` bypasses this via [`Self::paste_agent_clipboard`].
    fn try_paste_large_text_as_attachment(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(pasted) = item.text() else {
            return false;
        };
        let Some(chip) = large_paste_attachment(&pasted) else {
            return false;
        };
        let label = chip.label.clone();
        self.insert_inline_attachment(chip, window, cx);
        self.set_info(format!("Attached {label} to agent prompt."));
        true
    }

    /// Sends the current prompt input to `local_id`, or queues it if the agent is currently busy.
    pub(crate) fn send_agent_prompt(
        &mut self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .agent_session(local_id, cx)
            .is_some_and(|session| session.rewinding)
        {
            return;
        }
        if self.defer_send_until_local_transcript(local_id, cx) {
            return;
        }
        let input_entity = self.agents.prompt_input.clone();
        let content = input_entity.read(cx).content();
        let Some((prompt, attachments)) = self.agent_session(local_id, cx).and_then(|session| {
            if !session.pending_image_pastes.is_empty() {
                return None;
            }
            let (prompt, attachments) = extract_prompt_with_inline_attachments(
                &content,
                &self.agents.inline_attachments,
                &session.attachments,
            );
            if prompt.is_empty() && attachments.is_empty() {
                None
            } else {
                Some((prompt, attachments))
            }
        }) else {
            return;
        };

        let local_id = self.ensure_agent_session_connected(local_id, cx);
        if self
            .agent_session(local_id, cx)
            .is_none_or(|session| !session.hub_connected)
        {
            cx.notify();
            return;
        }

        // A pending Cursor plan keeps `WaitingForApproval` (busy). Without dismissing it first,
        // Enter only enqueues the prompt and `dispatch_next_queued_prompt` never runs.
        if self
            .agent_session(local_id, cx)
            .is_some_and(|session| session.pending_plan.is_some())
        {
            self.respond_agent_plan(local_id, false, cx);
        }

        let Some((hub_connected, is_busy)) = self
            .agent_session(local_id, cx)
            .map(|s| (s.hub_connected, s.run_state.is_busy()))
        else {
            return;
        };
        if !hub_connected {
            cx.notify();
            return;
        }

        let cwd = self.bound_agent_cwd();
        if is_busy {
            AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |s| {
                s.attachments.clear();
                s.prompt_queue.enqueue(prompt, attachments);
            });
        } else {
            if !self.dispatch_agent_prompt(local_id, &prompt, &attachments, cx) {
                cx.notify();
                return;
            }
            AgentRegistry::with_session_mut(&cwd, local_id, false, cx, |s| {
                s.attachments.clear();
            });
        }

        self.agents.inline_attachments.clear();
        self.agents.expanded_skill_draft = None;
        self.stop_agent_dictation_for_send(cx);
        input_entity.update(cx, |state, cx| state.set_value("", window, cx));
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(super) fn dispatch_agent_prompt(
        &self,
        local_id: LocalSessionId,
        prompt: &str,
        attachments: &[ContextAttachment],
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let cwd = self.bound_agent_cwd();
        AgentRegistry::dispatch_prompt_now(&cwd, local_id, prompt, attachments, cx)
    }

    /// Cancels an active agent turn.
    pub(crate) fn cancel_agent_turn(
        &mut self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd();
        if let Err(err) = AgentRegistry::cancel_turn(&cwd, local_id, cx) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        cx.notify();
    }

    /// Attaches the active editor file/selection, or a focused terminal selection, as a context
    /// chip on the focused agent session (`⌘⇧L`).
    pub(crate) fn attach_active_editor_context_to_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.attach_terminal_selection_to_agent(window, cx) {
            return;
        }

        let Some(doc) = self.active_focused_document() else {
            self.set_info("Open a file first to attach context to an agent.");
            cx.notify();
            return;
        };
        let doc_id = doc.id();
        let path = doc
            .path()
            .map_or_else(|| PathBuf::from(doc.display_name()), Path::to_path_buf);
        let display = doc.display_name();

        let (line_range, snippet) = self
            .editors
            .get(&doc_id)
            .and_then(|slot| {
                let state = slot.state.read(cx);
                selected_lines(state.value().as_ref(), state.selected_range())
                    .map(|(range, excerpt)| (Some(range), excerpt.map(ToOwned::to_owned)))
            })
            .unwrap_or_default();

        let label = match line_range {
            Some((s, e)) => format!("{display}:{s}-{e}"),
            None => display,
        };
        let chip = ContextAttachment {
            label,
            path,
            line_range,
            snippet,
            image: None,
            prompt_skill: false,
            inline_range: None,
        };
        self.insert_inline_attachment(chip, window, cx);
    }

    /// When the terminal canvas is focused and has a non-empty selection, attaches that text as a
    /// context chip (`⌘⇧L`). Returns `true` when a terminal selection was attached.
    fn attach_terminal_selection_to_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(text) = (self.terminal_open && self.terminal.read(cx).is_focused(window))
            .then(|| self.terminal.read(cx).selected_text())
            .flatten()
        else {
            return false;
        };
        let line_count = text.lines().count().max(1);
        let label = if line_count == 1 {
            String::from("Terminal selection")
        } else {
            format!("Terminal selection ({line_count} lines)")
        };
        let chip = ContextAttachment {
            label,
            path: PathBuf::from("terminal"),
            line_range: None,
            snippet: Some(text),
            image: None,
            prompt_skill: false,
            inline_range: None,
        };
        self.insert_inline_attachment(chip, window, cx);
        true
    }

    fn ensure_agent_composer_ready(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.config.agent_dock_visible && !self.agents.fullscreen_open {
            self.config.agent_dock_visible = true;
            self.persist_config_async(cx);
        }
        if self.active_agent_session_id(cx).is_none()
            && let Some(provider) = self.default_chat_provider(cx)
        {
            self.spawn_agent_session(provider, window, cx);
        }
    }

    /// Inserts a non-image context chip inline at the composer cursor, falling back to the top
    /// attachment bar only if the textarea cannot accept tokens right now (e.g. active IME).
    fn insert_inline_attachment(
        &mut self,
        chip: ContextAttachment,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.ensure_agent_composer_ready(window, cx);
        let token_id = next_inline_token_id(&mut self.agents.inline_attachment_seq);
        let token = inline_token_for_attachment(&token_id, &chip);
        let token_id_for_lookup = token_id.clone();

        let inserted = self.agents.prompt_input.update(cx, |input, cx| {
            let text = input.value();
            let selection = input.selected_range();
            let (lead_space, trail_space) = inline_insert_padding(text.as_ref(), selection);
            input.replace_with_token(token, window, cx)?;
            if let Some(mut span_range) = input
                .tokens()
                .iter()
                .find(|span| span.token().id().as_ref() == token_id_for_lookup.as_str())
                .map(InlineTokenSpan::range)
            {
                if lead_space {
                    input.set_selected_range(span_range.start..span_range.start, cx);
                    input.insert(" ", window, cx);
                    span_range = (span_range.start + 1)..(span_range.end + 1);
                }
                input.set_selected_range(span_range.end..span_range.end, cx);
                if trail_space {
                    input.insert(" ", window, cx);
                }
            }
            Ok::<(), InlineTokenError>(())
        });

        if inserted.is_ok() {
            self.agents.inline_attachments.insert(token_id, chip);
            self.focus_agent_prompt_input(window, cx);
            cx.notify();
        } else {
            self.push_agent_context_chip(chip, window, cx);
        }
    }

    fn push_agent_context_chip(
        &mut self,
        chip: ContextAttachment,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.ensure_agent_composer_ready(window, cx);
        if let Some(active_id) = self.active_agent_session_id(cx) {
            let cwd = self.bound_agent_cwd();
            // Already inside a `CresoWorkspace` update (e.g. ⌘V paste); skip the
            // registry window notify and refresh via `cx.notify` below.
            AgentRegistry::with_session_mut(&cwd, active_id, false, cx, |s| {
                s.attachments.push(chip);
            });
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }
}

pub(crate) struct QueuedPromptEdit {
    pub(crate) id: u64,
    pub(super) input: Entity<TextareaState>,
    pub(super) inline_attachments: HashMap<String, ContextAttachment>,
    header_attachments: Vec<ContextAttachment>,
    pub(crate) resume_queue: bool,
}

impl SessionViewUi {
    fn discard_queue_edit(&mut self, id: u64) -> bool {
        self.queue_edit
            .take_if(|edit| edit.id == id)
            .is_some_and(|edit| edit.resume_queue)
    }
}

impl CresoWorkspace {
    pub(super) fn edit_queued_prompt(
        &mut self,
        local_id: u64,
        id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(item) = self.agent_session_ref(local_id, cx).and_then(|session| {
            if session.ui.queue_edit.is_some() || session.state.send_now == Some(id) {
                return None;
            }
            session
                .state
                .prompt_queue
                .iter()
                .find(|item| item.id == id)
                .cloned()
        }) else {
            return;
        };
        let (content, inline_attachments, header_attachments) =
            build_input_content_from_attachments(
                &item.text,
                &item.attachments,
                &mut self.agents.inline_attachment_seq,
            );
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 5));
        input.update(cx, |state, cx| {
            state.set_value(content, window, cx);
            state.focus(window, cx);
        });
        if let Some(ui) = self.agent_ui_mut(local_id, cx) {
            ui.queue_edit = Some(QueuedPromptEdit {
                id,
                input,
                inline_attachments,
                header_attachments,
                resume_queue: false,
            });
        }
        cx.notify();
    }

    pub(super) fn finish_queued_prompt_edit(
        &mut self,
        local_id: u64,
        id: u64,
        save: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let extracted = self.agent_session_ref(local_id, cx).and_then(|session| {
            let edit = session
                .ui
                .queue_edit
                .as_ref()
                .filter(|edit| edit.id == id)?;
            if save {
                let content = edit.input.read(cx).content();
                let (text, attachments) = extract_prompt_with_inline_attachments(
                    &content,
                    &edit.inline_attachments,
                    &edit.header_attachments,
                );
                Some(Some((text, attachments)))
            } else {
                Some(None)
            }
        });
        let Some(maybe_save) = extracted else {
            return;
        };
        let cwd = self.bound_agent_cwd();
        if let Some((text, attachments)) = maybe_save {
            let saved = AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |s| {
                s.prompt_queue.edit(id, &text, attachments)
            })
            .unwrap_or(false);
            if !saved {
                self.set_error("Add a message or keep a file attachment before saving.");
                cx.notify();
                return;
            }
        }
        let resume = self
            .agent_ui_mut(local_id, cx)
            .is_some_and(|ui| ui.discard_queue_edit(id));
        if resume {
            AgentRegistry::dispatch_next_queued_prompt(&cwd, local_id, cx);
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(super) fn remove_queued_prompt(
        &mut self,
        local_id: u64,
        id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd();
        AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |s| {
            s.prompt_queue.remove(id);
            if s.send_now == Some(id) {
                s.send_now = None;
            }
        });
        let resume = self
            .agent_ui_mut(local_id, cx)
            .is_some_and(|ui| ui.discard_queue_edit(id));
        if resume {
            AgentRegistry::dispatch_next_queued_prompt(&cwd, local_id, cx);
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(super) fn clear_queued_prompts(
        &mut self,
        local_id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd();
        AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |s| {
            s.prompt_queue.clear();
            s.send_now = None;
        });
        if let Some(ui) = self.agent_ui_mut(local_id, cx) {
            ui.queue_edit = None;
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(super) fn send_queued_prompt_now(
        &mut self,
        local_id: u64,
        id: u64,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agent_session_ref(local_id, cx).is_some_and(|session| {
            session
                .ui
                .queue_edit
                .as_ref()
                .is_some_and(|edit| edit.id == id)
        }) {
            return;
        }
        let cwd = self.bound_agent_cwd();
        if let Err(err) = AgentRegistry::send_queued_prompt_now(&cwd, local_id, id, true, cx) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        cx.notify();
    }
}

type SelectedLines<'a> = ((usize, usize), Option<&'a str>);

fn selected_lines(text: &str, selection: Range<usize>) -> Option<SelectedLines<'_>> {
    if selection.start == selection.end {
        return None;
    }
    let start = selection.start.min(selection.end).min(text.len());
    let end = selection.start.max(selection.end).min(text.len());
    let start_line = text.get(..start).map_or(1, line_number);
    let end_line = text.get(..end).map_or(start_line, line_number);
    Some(((start_line, end_line), text.get(start..end)))
}

fn line_number(prefix: &str) -> usize {
    prefix.bytes().filter(|&byte| byte == b'\n').count() + 1
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QueueAction {
    ClearSendNow,
    Dispatch,
    Pause,
}

pub(crate) fn queue_action(
    state: AgentRunState,
    send_now: bool,
    stop_reason: Option<&str>,
) -> QueueAction {
    let reason = stop_reason.map(str::to_ascii_lowercase);
    if state == AgentRunState::Error || matches!(reason.as_deref(), Some("error" | "failed")) {
        QueueAction::ClearSendNow
    } else if send_now
        || !matches!(
            reason.as_deref(),
            Some("cancelled" | "canceled" | "interrupted")
        )
    {
        QueueAction::Dispatch
    } else {
        QueueAction::Pause
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_lines_and_excerpt_for_forward_and_backward_selections() {
        let text = "one\nβeta\nend";
        let start = "one\n".len();
        let end = "one\nβeta\n".len();
        assert_eq!(
            selected_lines(text, start..end),
            Some(((2, 3), Some("βeta\n")))
        );
        let backward = Range {
            start: end,
            end: start,
        };
        assert_eq!(
            selected_lines(text, backward),
            Some(((2, 3), Some("βeta\n")))
        );
        assert_eq!(selected_lines(text, start..start), None);
        assert_eq!(
            selected_lines(text, start + 1..text.len() + 3),
            Some(((1, 3), None))
        );
    }

    #[test]
    fn only_explicit_send_now_resumes_queue_after_cancellation() {
        for reason in ["cancelled", "CANCELED", "Interrupted"] {
            assert_eq!(
                queue_action(AgentRunState::Idle, false, Some(reason)),
                QueueAction::Pause
            );
            assert_eq!(
                queue_action(AgentRunState::Idle, true, Some(reason)),
                QueueAction::Dispatch
            );
        }
        assert_eq!(
            queue_action(AgentRunState::Idle, false, Some("end_turn")),
            QueueAction::Dispatch
        );
        assert_eq!(
            queue_action(AgentRunState::Idle, false, None),
            QueueAction::Dispatch
        );
    }

    #[test]
    fn never_dispatches_a_queued_prompt_after_failure() {
        assert_eq!(
            queue_action(AgentRunState::Error, true, None),
            QueueAction::ClearSendNow
        );
        for reason in ["error", "FAILED"] {
            assert_eq!(
                queue_action(AgentRunState::Idle, true, Some(reason)),
                QueueAction::ClearSendNow
            );
        }
    }
}
