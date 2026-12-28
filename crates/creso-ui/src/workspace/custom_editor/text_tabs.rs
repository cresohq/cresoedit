//! Open With and focus for alternative views of a normal text tab.
use creso_core::DocumentId;
use creso_extensions::editors::Input;
use creso_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};
use creso_kit::{
    AnyElement, Context, Focusable as _, IntoElement as _, ParentElement as _, Styled as _, Window,
    div,
};

use super::{CustomEditorView, EditorChoice};
use crate::workspace::{CresoWorkspace, render_cx::RenderCx};

pub(crate) fn shown(ws: &CresoWorkspace, id: DocumentId) -> bool {
    ws.extensions.custom_editors.view(id).is_some()
}

pub(crate) fn can_toggle(ws: &CresoWorkspace) -> bool {
    let tabs = &ws.extensions.custom_editors;
    ws.active_focused_doc_id().is_some_and(|id| {
        tabs.text_mode.contains_key(&id)
            || (tabs.view(id).is_some()
                && ws
                    .tabs
                    .document(id)
                    .is_some_and(creso_core::Document::can_edit_text))
    })
}

pub(crate) fn toggle(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(id) = ws.active_focused_doc_id() else {
        return;
    };
    if let Some((choice, _)) = ws.extensions.custom_editors.text_mode.get(&id) {
        show_grid(ws, id, choice.clone(), window, cx);
    } else if can_toggle(ws) {
        request_text(ws, id, window, cx);
    }
}

pub(crate) fn attach(
    ws: &mut CresoWorkspace,
    id: DocumentId,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let tabs = &mut ws.extensions.custom_editors;
    if !tabs.any() || tabs.text_mode.contains_key(&id) || tabs.view(id).is_some() {
        return;
    }
    let Some(path) = ws
        .tabs
        .document(id)
        .filter(|doc| doc.can_edit_text())
        .and_then(|doc| doc.path())
    else {
        return;
    };
    if creso_ssh::is_remote(path) {
        return;
    }
    let Some(choice) = tabs
        .pending
        .remove(path)
        .or_else(|| tabs.default_for(path))
        .filter(|choice| choice.text_buffer)
    else {
        return;
    };
    let Some(slot) = ws.editors.get(&id) else {
        return;
    };
    if let Some(view) = tabs.create(
        id,
        path.into(),
        choice,
        Some(slot.state.clone()),
        window,
        cx,
    ) && focus
    {
        view.read(cx).focus_handle(cx).focus(window, cx);
    }
}

/// Also covers files restored before the extension inventory arrived.
pub(crate) fn refresh(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let tabs = &mut ws.extensions.custom_editors;
    let offered = |choice: &EditorChoice| {
        tabs.providers.iter().any(|provider| {
            provider.editors.extension_id() == choice.extension
                && provider
                    .editors
                    .editors()
                    .iter()
                    .any(|e| e.text_buffer && e.id == choice.editor)
        })
    };
    tabs.text_mode.retain(|_, (choice, _)| offered(choice));
    tabs.views.retain(|_, (view, _)| {
        view.read(cx)
            .text
            .as_ref()
            .is_none_or(|text| offered(&text.choice))
    });
    if !tabs.providers.iter().any(|provider| {
        provider
            .editors
            .editors()
            .iter()
            .any(|e| e.text_buffer && e.default)
    }) {
        return;
    }
    for id in ws.editors.keys().copied().collect::<Vec<_>>() {
        let focused = ws.active_focused_doc_id() == Some(id)
            && ws
                .editors
                .get(&id)
                .is_some_and(|slot| slot.state.read(cx).focus_handle(cx).is_focused(window));
        attach(ws, id, focused, window, cx);
    }
}

pub(super) fn show_grid(
    ws: &mut CresoWorkspace,
    id: DocumentId,
    choice: EditorChoice,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(path) = ws
        .tabs
        .document(id)
        .and_then(|doc| doc.path())
        .map(std::path::PathBuf::from)
    else {
        return;
    };
    let tabs = &mut ws.extensions.custom_editors;
    if let Some(view) = tabs.view(id)
        && view.read(cx).queue.running
    {
        ws.set_info(tr!("extensions.shared.wait_for_the_current_edit_to"));
        cx.notify();
        return;
    }
    let token = tabs.text_mode.remove(&id).and_then(|(old, token)| {
        if old.extension == choice.extension && old.editor == choice.editor {
            token
        } else {
            None
        }
    });
    tabs.remove(id);
    tabs.set_pending(path, choice);
    ws.activate_open_tab(id, window, cx);
    attach(ws, id, true, window, cx);
    if let Some(token) = token
        && let Some(view) = ws.extensions.custom_editors.view(id)
    {
        view.update(cx, |v, _| {
            if let Some(text) = &mut v.text {
                text.token = Some(token);
            }
        });
    }
    cx.notify();
}

pub(super) fn show_text(
    ws: &mut CresoWorkspace,
    id: DocumentId,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let tabs = &mut ws.extensions.custom_editors;
    if let Some((view, _)) = tabs.views.remove(&id)
        && let Some(text) = &view.read(cx).text
    {
        tabs.text_mode
            .insert(id, (text.choice.clone(), text.token.clone()));
        if ws.active_focused_doc_id() == Some(id) {
            ws.focus_active_editor(window, cx);
        }
        cx.notify();
    }
}

pub(crate) fn undo(ws: &CresoWorkspace, redo: bool, cx: &mut Context<'_, CresoWorkspace>) -> bool {
    let Some(view) = ws
        .active_focused_doc_id()
        .and_then(|id| ws.extensions.custom_editors.view(id))
    else {
        return false;
    };
    view.update(cx, |view, cx| {
        view.send(if redo { Input::Redo } else { Input::Undo }, cx);
    });
    true
}

pub(crate) fn render_bar(
    ws: &CresoWorkspace,
    id: DocumentId,
    cx: &RenderCx<'_>,
) -> Option<AnyElement> {
    let choice = ws.extensions.custom_editors.text_mode.get(&id)?.0.clone();
    Some(
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .px_2()
            .py_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(
                div()
                    .flex_1()
                    .child(tr!("extensions.text_tabs.editing_as_text")),
            )
            .child(
                Button::new(("show-extension-editor", id.raw()))
                    .xsmall()
                    .ghost()
                    .label(tr!("extensions.text_tabs.show_as", choice = choice.title))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        show_grid(ws, id, choice.clone(), window, cx);
                    })),
            )
            .into_any_element(),
    )
}

pub(crate) fn request_text(
    ws: &mut CresoWorkspace,
    id: DocumentId,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(view) = ws.extensions.custom_editors.view(id) else {
        return false;
    };
    view.update(cx, CustomEditorView::show_text);
    ws.activate_open_tab(id, window, cx);
    true
}
