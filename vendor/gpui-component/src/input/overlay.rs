use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyElement, App, Entity, EntityId, Global, IntoElement, Subscription, Window};

use super::{
    InputBaseState, InputModeKind,
    popovers::{CodeActionMenu, CompletionMenu, DiagnosticPopover, HoverPopover},
};
use gpui_base::input::CompletionHighlighter;

#[derive(Default)]
struct InputOverlayRegistry {
    hosts: HashMap<EntityId, InputOverlayHost>,
}

impl InputOverlayRegistry {
    fn remove(id: EntityId, cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().hosts.remove(&id);
        }
    }
}

impl Global for InputOverlayRegistry {}

struct InputOverlayHost {
    _subscriptions: [Subscription; 2],
    /// The language-feature popovers. Only a code editor has them.
    lsp: Option<LspOverlays>,
}

/// Identifies one version of an overlay's content.
///
/// Sync runs on every frame, so the check for "did this change" must not touch
/// the content itself: the completion list can hold hundreds of items, each
/// with its own documentation. The engine bumps a revision when it swaps the
/// content, and the popovers are keyed by cheap identity instead — a revision,
/// an `Rc` pointer, or a range.
#[derive(PartialEq, Eq, Default)]
struct OverlaySignature {
    open: bool,
    revision: u64,
}

/// The popovers driven by language features: completion, code actions, hover
/// and diagnostics. They belong to a code editor, so they are built and synced
/// by [`OverlayMode`], where the state's kind is concrete.
pub(crate) struct LspOverlays {
    completion: Entity<CompletionMenu>,
    code_actions: Entity<CodeActionMenu>,
    hover: Option<Entity<HoverPopover>>,
    diagnostic: Option<Entity<DiagnosticPopover>>,
    completion_signature: OverlaySignature,
    code_action_signature: OverlaySignature,
    hover_signature: Option<std::ops::Range<usize>>,
    diagnostic_signature: Option<std::rc::Rc<gpui_base::input::DiagnosticEntry>>,
    /// Highlighter last copied onto the completion menu.
    ///
    /// Compared by `Rc` identity, so swapping the host's closure repaints an
    /// open menu without rebuilding its items.
    completion_highlight: Option<Rc<CompletionHighlighter>>,
}

/// What the state read out of the engine for one sync pass.
///
/// Deliberately free of content: only what is needed to decide whether a
/// popover is shown and whether it changed. The content is read from the state
/// again, on the frames where it actually did.
pub(crate) struct LspSnapshot {
    completion: OverlaySignature,
    completion_start: Option<usize>,
    code_action: OverlaySignature,
    hover: Option<std::ops::Range<usize>>,
    diagnostic: Option<std::rc::Rc<gpui_base::input::DiagnosticEntry>>,
    cursor: usize,
}

impl LspSnapshot {
    fn has_overlay(&self) -> bool {
        self.completion.open
            || self.code_action.open
            || self.hover.is_some()
            || self.diagnostic.is_some()
    }
}

/// What the UI layer needs from each kind of input.
///
/// The UI layer is generic over the mode, so it cannot name the editor's state
/// type. This trait is the seam: the code-editor implementation is the only one
/// that builds language-feature popovers, and inside it the state is an
/// `Entity<EditorState>`, which those popovers take.
///
/// Entirely internal: nothing public is generic over the mode any more.
pub(crate) trait OverlayMode: InputModeKind + Sized {
    /// Reads the language-feature state this mode shows, if any.
    fn lsp_snapshot(_state: &InputBaseState<Self>, _cx: &App) -> Option<LspSnapshot> {
        None
    }

    /// Installs the routing that lets an open menu consume actions first.
    fn install_action_handler(_state: &Entity<InputBaseState<Self>>, _cx: &mut App) {}

    fn build_lsp(_state: &Entity<InputBaseState<Self>>, _cx: &mut App) -> Option<LspOverlays> {
        None
    }

    /// Syncs the language-feature popovers and returns the visible elements.
    fn sync_lsp(
        _lsp: &mut LspOverlays,
        _state: &Entity<InputBaseState<Self>>,
        _snapshot: &LspSnapshot,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Vec<AnyElement> {
        Vec::new()
    }
}

impl OverlayMode for crate::input::InputMode {}
impl OverlayMode for crate::input::TextareaMode {}

impl OverlayMode for crate::input::EditorMode {
    fn install_action_handler(state: &Entity<InputBaseState<Self>>, cx: &mut App) {
        let id = state.entity_id();
        state.update(cx, move |state, _| {
            state.set_overlay_action_handler(move |kind, action, window, cx| {
                let menus = cx
                    .try_global::<InputOverlayRegistry>()
                    .and_then(|registry| registry.hosts.get(&id))
                    .and_then(|host| host.lsp.as_ref())
                    .map(|lsp| (lsp.completion.clone(), lsp.code_actions.clone()));
                let Some((completion, code_actions)) = menus else {
                    return false;
                };
                match kind {
                    gpui_base::input::InputOverlayKind::Completion => {
                        completion.update(cx, |menu, cx| menu.handle_action(action, window, cx))
                    }
                    gpui_base::input::InputOverlayKind::CodeAction => {
                        code_actions.update(cx, |menu, cx| menu.handle_action(action, window, cx))
                    }
                }
            });
        });
    }

    fn lsp_snapshot(state: &InputBaseState<Self>, _cx: &App) -> Option<LspSnapshot> {
        let completion = state.completion_menu_state();
        let code_actions = state.code_action_menu_state();
        Some(LspSnapshot {
            completion: OverlaySignature {
                open: completion.open,
                revision: completion.revision(),
            },
            completion_start: completion.trigger_start_offset,
            code_action: OverlaySignature {
                open: code_actions.open,
                revision: code_actions.revision(),
            },
            hover: state
                .hover_popover()
                .map(|popover| popover.symbol_range.clone()),
            diagnostic: state.diagnostic_popover(),
            cursor: state.cursor(),
        })
    }

    fn build_lsp(state: &Entity<InputBaseState<Self>>, cx: &mut App) -> Option<LspOverlays> {
        Some(LspOverlays {
            completion: CompletionMenu::new(state.clone(), cx),
            code_actions: CodeActionMenu::new(state.clone(), cx),
            hover: None,
            diagnostic: None,
            completion_signature: OverlaySignature::default(),
            code_action_signature: OverlaySignature::default(),
            hover_signature: None,
            diagnostic_signature: None,
            completion_highlight: None,
        })
    }

    fn sync_lsp(
        lsp: &mut LspOverlays,
        state: &Entity<InputBaseState<Self>>,
        snapshot: &LspSnapshot,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let cursor = snapshot.cursor;

        let highlight = state.read(cx).lsp().completion_highlighter().clone();
        if lsp
            .completion_highlight
            .as_ref()
            .is_none_or(|current| !Rc::ptr_eq(current, &highlight))
        {
            lsp.completion_highlight = Some(highlight.clone());
            lsp.completion
                .update(cx, |menu, cx| menu.set_highlight(highlight, cx));
        }

        if snapshot.completion != lsp.completion_signature {
            lsp.completion_signature = OverlaySignature {
                open: snapshot.completion.open,
                revision: snapshot.completion.revision,
            };
            let open = snapshot.completion.open;
            let start = snapshot.completion_start;
            // Read the items only now, on a frame where they changed.
            let (query, items) = {
                let menu = state.read(cx).completion_menu_state();
                (menu.query.clone(), menu.items.clone())
            };
            lsp.completion.update(cx, |menu, cx| {
                if open {
                    menu.update_query(start.unwrap_or(cursor), query);
                    menu.show(cursor, items, window, cx);
                } else {
                    menu.hide(cx);
                }
            });
        }

        if snapshot.code_action != lsp.code_action_signature {
            lsp.code_action_signature = OverlaySignature {
                open: snapshot.code_action.open,
                revision: snapshot.code_action.revision,
            };
            let open = snapshot.code_action.open;
            let items = state.read(cx).code_action_menu_state().items.clone();
            lsp.code_actions.update(cx, |menu, cx| {
                if open {
                    menu.show(cursor, items, window, cx);
                } else {
                    menu.hide(cx);
                }
            });
        }

        // A hover popover is anchored to one symbol, so a new range means new
        // content and the same range means the same content.
        if snapshot.hover != lsp.hover_signature {
            lsp.hover_signature = snapshot.hover.clone();
            let popover = state
                .read(cx)
                .hover_popover()
                .map(|popover| (popover.symbol_range.clone(), popover.hover.clone()));
            lsp.hover = popover.map(|(symbol_range, hover)| {
                HoverPopover::new(state.clone(), symbol_range, &hover, cx)
            });
        }

        // The engine hands out the diagnostic behind an `Rc`, so pointer
        // identity already answers "is this the same entry".
        let diagnostic_changed = match (&snapshot.diagnostic, &lsp.diagnostic_signature) {
            (Some(new), Some(old)) => !std::rc::Rc::ptr_eq(new, old),
            (None, None) => false,
            _ => true,
        };
        if diagnostic_changed {
            lsp.diagnostic_signature = snapshot.diagnostic.clone();
            lsp.diagnostic = snapshot
                .diagnostic
                .as_deref()
                .map(|entry| DiagnosticPopover::new(entry, state.clone(), cx));
        }

        let mut floating = Vec::with_capacity(4);
        if snapshot.completion.open {
            floating.push(lsp.completion.clone().into_any_element());
        }
        if snapshot.code_action.open {
            floating.push(lsp.code_actions.clone().into_any_element());
        }
        if let Some(hover) = lsp.hover.as_ref() {
            floating.push(hover.clone().into_any_element());
        }
        if let Some(diagnostic) = lsp.diagnostic.as_ref() {
            floating.push(diagnostic.clone().into_any_element());
        }
        floating
    }
}

impl InputOverlayHost {
    fn is_needed<M: OverlayMode>(state: &InputBaseState<M>, cx: &App) -> bool {
        M::lsp_snapshot(state, cx).is_some_and(|lsp| lsp.has_overlay())
    }

    fn new<M: OverlayMode>(state: Entity<InputBaseState<M>>, cx: &mut App) -> Self {
        let id = state.entity_id();
        let dismissed = cx.observe(&state, move |state, cx| {
            if !Self::is_needed(state.read(cx), cx) {
                InputOverlayRegistry::remove(id, cx);
            }
        });
        let released = cx.observe_release(&state, move |_, cx| {
            InputOverlayRegistry::remove(id, cx);
        });
        Self {
            _subscriptions: [dismissed, released],
            lsp: M::build_lsp(&state, cx),
        }
    }

    fn sync<M: OverlayMode>(
        &mut self,
        state: &Entity<InputBaseState<M>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let snapshot = M::lsp_snapshot(state.read(cx), cx);
        match (self.lsp.as_mut(), snapshot.as_ref()) {
            (Some(lsp), Some(snapshot)) => M::sync_lsp(lsp, state, snapshot, window, cx),
            _ => Vec::new(),
        }
    }
}

pub(super) fn render_overlays<M: OverlayMode>(
    state: &Entity<InputBaseState<M>>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    M::install_action_handler(state, cx);
    if !InputOverlayHost::is_needed(state.read(cx), cx) {
        InputOverlayRegistry::remove(state.entity_id(), cx);
        return Vec::new();
    }

    if !cx.has_global::<InputOverlayRegistry>() {
        cx.set_global(InputOverlayRegistry::default());
    }

    let id = state.entity_id();
    let mut host = cx
        .global_mut::<InputOverlayRegistry>()
        .hosts
        .remove(&id)
        .unwrap_or_else(|| InputOverlayHost::new(state.clone(), cx));
    let overlays = host.sync(state, window, cx);
    cx.global_mut::<InputOverlayRegistry>()
        .hosts
        .insert(id, host);
    overlays
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, ParentElement, Render, SharedString, Styled, div};
    use gpui_base::input::CodeActionItem;
    use gpui_base::input::DiagnosticEntry;
    use lsp_types::{CodeAction, CompletionItem, Hover, HoverContents, MarkedString};

    struct OverlayProbe {
        state: Entity<crate::input::EditorState>,
    }

    impl Render for OverlayProbe {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div()
        }
    }

    /// A frame that changed nothing must not rebuild the popovers.
    ///
    /// Sync runs every frame, so the change check has to be cheap and stable.
    /// It is keyed on a revision the engine bumps when it swaps the content;
    /// forgetting to bump, or comparing the content itself again, both show up
    /// here.
    #[gpui::test]
    fn unchanged_content_keeps_the_overlay_signature(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (probe, cx) = cx.add_window_view(|window, cx| OverlayProbe {
            state: cx.new(|cx| crate::input::EditorState::new(window, cx).language("sql")),
        });
        let state = probe.read_with(cx, |probe, _| probe.state.clone());

        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.present_completion_items(
                    0,
                    "f",
                    vec![CompletionItem {
                        label: "foo".into(),
                        ..Default::default()
                    }],
                    cx,
                );
            });

            let mut host = InputOverlayHost::new(state.clone(), cx);
            host.sync(&state, window, cx);
            let after_first = host.lsp.as_ref().unwrap().completion_signature.revision;

            // A second pass over untouched content.
            host.sync(&state, window, cx);
            assert_eq!(
                host.lsp.as_ref().unwrap().completion_signature.revision,
                after_first,
                "an unchanged frame must not bump the signature"
            );

            // Swapping the items must be noticed.
            state.update(cx, |state, cx| {
                state.present_completion_items(
                    0,
                    "f",
                    vec![CompletionItem {
                        label: "bar".into(),
                        ..Default::default()
                    }],
                    cx,
                );
            });
            host.sync(&state, window, cx);
            assert_ne!(
                host.lsp.as_ref().unwrap().completion_signature.revision,
                after_first,
                "new items must be noticed"
            );
        });
    }

    #[gpui::test]
    fn dropping_the_editor_overlay_host_releases_its_menus(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        let editor =
            window.update(|window, cx| cx.new(|cx| crate::input::EditorState::new(window, cx)));
        let (completion, code_actions) = window.update(|window, cx| {
            let host = InputOverlayHost::new(editor.clone(), cx);
            let menus = host.lsp.as_ref().unwrap();
            (menus.completion.downgrade(), menus.code_actions.downgrade())
        });

        cx.run_until_parked();
        assert!(completion.upgrade().is_none());
        assert!(code_actions.upgrade().is_none());
    }

    #[gpui::test]
    fn editor_overlays_unregister_without_another_render(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        let editor =
            window.update(|window, cx| cx.new(|cx| crate::input::EditorState::new(window, cx)));
        let id = editor.entity_id();
        let registered = move |_: &mut Window, cx: &mut App| {
            cx.global::<InputOverlayRegistry>().hosts.contains_key(&id)
        };
        let show = |window: &mut Window, cx: &mut App| {
            editor.update(cx, |state, cx| {
                state.present_completion_items(0, "", vec![CompletionItem::default()], cx);
            });
            assert_eq!(render_overlays(&editor, window, cx).len(), 1);
        };

        window.update(show);
        assert!(window.update(registered));
        window.update(|_, cx| editor.update(cx, |state, cx| state.dismiss_completion_overlay(cx)));
        assert!(!window.update(registered));

        window.update(show);
        assert!(window.update(registered));
        window.update(|_, _| drop(editor));
        assert!(!window.update(registered));
    }

    #[gpui::test]
    fn facade_materializes_all_base_overlay_sessions(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (probe, cx) = cx.add_window_view(|window, cx| OverlayProbe {
            state: cx.new(|cx| crate::input::EditorState::new(window, cx).language("sql")),
        });
        let state = probe.read_with(cx, |probe, _| probe.state.clone());
        cx.update(|window, cx| {
            assert!(render_overlays(&state, window, cx).is_empty());
            assert!(state.read(cx).has_overlay_action_handler());
            state.update(cx, |state, cx| {
                state.set_value("foo bar foo", window, cx);
                state.present_completion_items(
                    0,
                    "f",
                    vec![CompletionItem {
                        label: "foo".into(),
                        ..Default::default()
                    }],
                    cx,
                );
                state.present_code_actions(
                    vec![CodeActionItem {
                        provider_id: SharedString::from("test"),
                        action: CodeAction {
                            title: "Fix".into(),
                            ..Default::default()
                        },
                    }],
                    cx,
                );
                state.present_hover(
                    0..1,
                    Hover {
                        contents: HoverContents::Scalar(MarkedString::String("docs".into())),
                        range: None,
                    },
                    cx,
                );
                state.present_diagnostic(DiagnosticEntry::default(), cx);
            });

            let mut host = InputOverlayHost::new(state.clone(), cx);
            let overlays = host.sync(&state, window, cx);
            assert_eq!(overlays.len(), 4);
            assert_eq!(render_overlays(&state, window, cx).len(), 4);
            assert!(
                cx.global::<InputOverlayRegistry>()
                    .hosts
                    .contains_key(&state.entity_id())
            );

            state.update(cx, |state, cx| {
                assert!(state.route_overlay_action(Box::new(super::super::Escape), window, cx));
                assert!(!state.completion_menu_state().open);
                state.dismiss_code_action_overlay(cx);
                state.clear_hover_state(cx);
                state.clear_diagnostic_popover(cx);
            });
            assert!(host.sync(&state, window, cx).is_empty());
            assert!(render_overlays(&state, window, cx).is_empty());
            assert!(
                !cx.global::<InputOverlayRegistry>()
                    .hosts
                    .contains_key(&state.entity_id())
            );
        });

        let dropped_owner = cx.update(|window, cx| {
            let ephemeral = cx.new(|cx| crate::input::EditorState::new(window, cx).language("sql"));
            ephemeral.update(cx, |state, cx| {
                state.present_completion_items(
                    0,
                    "f",
                    vec![CompletionItem {
                        label: "foo".into(),
                        ..Default::default()
                    }],
                    cx,
                )
            });
            assert_eq!(render_overlays(&ephemeral, window, cx).len(), 1);
            ephemeral.update(cx, |state, cx| state.dismiss_completion_overlay(cx));
            assert!(render_overlays(&ephemeral, window, cx).is_empty());
            assert!(
                !cx.global::<InputOverlayRegistry>()
                    .hosts
                    .contains_key(&ephemeral.entity_id())
            );
            let owner = ephemeral.downgrade();
            drop(ephemeral);
            owner
        });
        cx.run_until_parked();
        assert!(dropped_owner.upgrade().is_none());
    }

    /// A completion that replaces a closed menu must insert over its own word.
    ///
    /// The keystroke that closes the old menu also starts the next request, and
    /// a fast provider answers before the overlay observes the closed frame.
    /// The menu then keeps the first word's trigger offset, so accepting the
    /// new item replaces from the old word and deletes the text between them.
    #[gpui::test]
    fn a_reopened_completion_inserts_over_the_new_trigger(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (probe, cx) = cx.add_window_view(|window, cx| OverlayProbe {
            state: cx.new(|cx| crate::input::EditorState::new(window, cx).language("sql")),
        });
        let state = probe.read_with(cx, |probe, _| probe.state.clone());

        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.set_value("foo bar", window, cx);
                state.set_selected_range(3..3, cx);
                state.present_completion_items(
                    0,
                    "foo",
                    vec![CompletionItem {
                        label: "first".into(),
                        ..Default::default()
                    }],
                    cx,
                );
            });
            assert_eq!(render_overlays(&state, window, cx).len(), 1);

            // The old menu closes and the answer for the second word arrives in
            // the same update, so the overlay never sees the closed frame.
            state.update(cx, |state, cx| {
                state.set_selected_range(7..7, cx);
                state.dismiss_completion_overlay(cx);
                state.present_completion_items(
                    4,
                    "bar",
                    vec![CompletionItem {
                        label: "second".into(),
                        ..Default::default()
                    }],
                    cx,
                );
            });
            assert_eq!(render_overlays(&state, window, cx).len(), 1);

            state.update(cx, |state, cx| {
                assert!(state.route_overlay_action(
                    Box::new(super::super::Enter {
                        secondary: false,
                        shift: false,
                    }),
                    window,
                    cx,
                ));
            });
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(state.read(cx).value().as_ref(), "foo second");
        });
    }
}
