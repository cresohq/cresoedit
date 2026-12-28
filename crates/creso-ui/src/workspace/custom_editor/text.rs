//! A second view on an ordinary text editor. Only the editor writes the buffer.
//! Mirror edits before dispatching the next input, including changes made by undo.
use creso_core::PaneId;
use creso_extensions::editors::{Effect, TextDelta, TextSync, validate_transaction};
use creso_kit::component::input::{EditorState, InputEditsEvent};
use creso_kit::{Context, Entity, Subscription, Window};

use super::EditorChoice;
use super::view::{CustomEditorEvent, CustomEditorView, Phase};

enum Apply {
    History(bool),
    Edit(Box<Effect>),
}

#[derive(Clone)]
pub(super) struct SavedView {
    token: String,
    first_column: usize,
    width: f32,
}

pub(super) struct TextBinding {
    pub(super) choice: EditorChoice,
    pub(super) token: Option<SavedView>,
    editor: Entity<EditorState>,
    pub(super) revision: u64,
    pending: Option<TextSync>,
    apply: Option<Apply>,
    show_text: bool,
    save: Option<bool>,
    _subscription: Subscription,
}

impl CustomEditorView {
    pub(super) fn bind_text(
        &mut self,
        editor: Entity<EditorState>,
        choice: EditorChoice,
        cx: &mut Context<'_, Self>,
    ) {
        let subscription = cx.subscribe(&editor, |view, _, event: &InputEditsEvent, cx| {
            let Some(text) = &mut view.text else { return };
            let Some((_, last)) = event.edits().last() else {
                return;
            };
            text.revision = text.revision.wrapping_add(1);
            let pending = text
                .pending
                .get_or_insert_with(|| TextSync::Changes(Vec::new()));
            if let TextSync::Changes(changes) = pending
                && changes.len().saturating_add(event.edits().len()) <= 128
            {
                changes.extend(event.edits().iter().map(|(edit, rope)| TextDelta {
                    range: edit.start_byte..edit.old_end_byte,
                    new_end: edit.new_end_byte,
                    after: rope.clone(),
                }));
            } else {
                *pending = TextSync::Snapshot(last.clone());
            }
            view.next_input(cx);
        });
        self.text = Some(TextBinding {
            choice,
            token: None,
            revision: 1,
            pending: Some(TextSync::Snapshot(editor.read(cx).text().clone())),
            editor,
            apply: None,
            show_text: false,
            save: None,
            _subscription: subscription,
        });
    }

    pub(crate) fn reset_text(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.revision = text.revision.wrapping_add(1);
            text.pending = Some(TextSync::Snapshot(text.editor.read(cx).text().clone()));
            self.next_input(cx);
        }
    }

    pub(super) fn sync_text(&mut self, cx: &Context<'_, Self>) -> bool {
        let (Some(text), Some(document)) = (&mut self.text, self.document.clone()) else {
            return false;
        };
        let Some(update) = text.pending.take() else {
            return false;
        };
        let token = text.token.take().map(|saved| {
            // The first render precedes measurement. A zero width would
            // scroll every column before the cursor out of view.
            self.viewport[2] = saved.width;
            self.columns = saved.first_column..saved.first_column;
            saved.token
        });
        let revision = text.revision;
        self.queue.running = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut initial = document.sync_text(revision, &update)?;
                    if let Some(token) = token {
                        match document.resume_view(&token) {
                            Ok((effect, top)) => return Ok((effect, Some(top))),
                            Err(_) => {
                                initial.message = Some(
                                    tr!(
                                        "extensions.custom_editor.the_previous_table_view_could_not"
                                    )
                                    .into(),
                                );
                            }
                        }
                    }
                    Ok::<_, creso_extensions::ExtensionError>((initial, None))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.document.is_none() {
                    return;
                }
                view.queue.finish();
                match result {
                    Ok((effect, top)) => {
                        view.phase = Phase::Open;
                        view.apply_effect(effect, cx);
                        if let Some(top) = top {
                            view.top = top;
                            view.clamp_top();
                        }
                        view.next_input(cx);
                    }
                    Err(error) => {
                        view.stop(
                            &tr!(
                                "extensions.custom_editor.could_not_update_the_grid_the",
                                error
                            ),
                            cx,
                        );
                        view.flush_actions(cx);
                    }
                }
            });
        })
        .detach();
        true
    }

    pub(super) fn apply_history(&mut self, redo: bool, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.apply = Some(Apply::History(redo));
            cx.emit(CustomEditorEvent::ApplyText);
        }
    }

    pub(super) fn propose(&mut self, effect: Effect, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.apply = Some(Apply::Edit(Box::new(effect)));
            cx.emit(CustomEditorEvent::ApplyText);
        }
    }

    pub(super) fn apply_text(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(text) = &mut self.text else { return };
        let Some(action) = text.apply.take() else {
            return;
        };
        let revision = text.revision;
        let result = text.editor.update(cx, |editor, cx| {
            if !editor.is_editable() || self.layout.read_only {
                return Err(tr!("extensions.custom_editor.the_text_is_read_only"));
            }
            match action {
                Apply::History(true) => editor.redo_edit(window, cx),
                Apply::History(false) => editor.undo_edit(window, cx),
                Apply::Edit(mut effect) => {
                    let transaction = effect
                        .transaction
                        .take()
                        .ok_or_else(|| tr!("extensions.custom_editor.missing_text_changes"))?;
                    validate_transaction(&transaction, revision, editor.text())?;
                    let edits: Vec<_> = transaction
                        .edits
                        .into_iter()
                        .map(|edit| (edit.range, edit.text))
                        .collect();
                    editor.apply_edits(&edits, window, cx);
                    return Ok(Some(*effect));
                }
            }
            Ok(None)
        });
        match result {
            Ok(Some(effect)) => self.apply_effect(effect, cx),
            Err(message) => cx.emit(CustomEditorEvent::Message(message.into())),
            Ok(None) => {}
        }
        // The editor emits its edit events after this update. Keep the queue locked
        // until they have advanced the revision and supplied the next delta.
        cx.defer_in(window, |view, _, cx| {
            view.queue.finish();
            view.next_input(cx);
        });
    }

    pub(super) fn show_text(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.show_text = true;
            if !self.queue.running {
                self.flush_actions(cx);
            }
        }
    }

    pub(crate) fn defer_text_save(&mut self, close: bool) -> bool {
        if self.queue.running
            && let Some(text) = &mut self.text
        {
            text.save = Some(close || text.save == Some(true));
            return true;
        }
        false
    }

    pub(crate) const fn defer_close(&mut self, pane: PaneId) -> bool {
        if self.queue.running {
            self.deferred_close = Some(pane);
        }
        self.queue.running
    }

    pub(super) fn flush_actions(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(close) = self.text.as_mut().and_then(|text| text.save.take()) {
            cx.emit(CustomEditorEvent::SaveText(close));
        }
        if let Some(pane) = self.deferred_close.take() {
            cx.emit(CustomEditorEvent::CloseTab(pane));
        } else if self
            .text
            .as_mut()
            .is_some_and(|text| std::mem::take(&mut text.show_text))
        {
            if self.layout.preserve_view
                && let Some(document) = self.document.clone()
            {
                let selection = self.selection;
                let top = self.top;
                self.queue.running = true;
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { document.capture_view(selection, top) })
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        view.queue.finish();
                        if view.queue.has_input()
                            || view.deferred_close.is_some()
                            || view
                                .text
                                .as_ref()
                                .is_some_and(|t| t.pending.is_some() || t.save.is_some())
                        {
                            if let Some(text) = &mut view.text {
                                text.show_text = true;
                            }
                            view.next_input(cx);
                            return;
                        }
                        if let Some(text) = &mut view.text {
                            if result.is_err() {
                                cx.emit(CustomEditorEvent::Message(
                                    tr!("extensions.custom_editor.could_not_save_the_table_view")
                                        .into(),
                                ));
                            }
                            text.token = result.ok().map(|token| SavedView {
                                token,
                                first_column: view.columns.start,
                                width: view.viewport[2],
                            });
                        }
                        cx.emit(CustomEditorEvent::ShowText);
                    });
                })
                .detach();
            } else {
                cx.emit(CustomEditorEvent::ShowText);
            }
        }
    }
}
