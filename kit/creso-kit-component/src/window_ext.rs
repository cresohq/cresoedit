// Modified for creso-kit; see kit/ORIGIN.md.
use crate::dialog::Dialog;
use crate::root::WindowState;
use gpui::{App, Window};

/// Extension trait for [`Window`] to open and close dialogs.
pub trait WindowExt: Sized {
    /// Opens a Dialog.
    ///
    /// The builder is a render closure, not a one-shot constructor. It may
    /// run again when the dialog layer is rebuilt while the dialog is open.
    /// View caching means a displayed frame need not rebuild the layer; the
    /// builder is not a periodic update callback. Keep it cheap and idempotent.
    ///
    /// Create persistent entities, such as an [`InputState`](crate::input::InputState)
    /// or a child view, before opening and capture their handles in the builder.
    /// Creating them with `cx.new(...)` inside the builder replaces them on
    /// each rebuild and loses their editing state.
    ///
    /// `open_dialog` initially focuses the dialog shell, replacing any focus
    /// set before the call. To choose initial content focus, set it only on
    /// the builder's first invocation, with a guard captured separately for
    /// each opening. Never focus unconditionally on subsequent rebuilds: that
    /// would steal focus from another control or a nested dialog.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// use std::cell::Cell;
    /// use creso_kit::{AppContext as _, Focusable as _};
    /// use creso_kit::component::{WindowExt as _, input::{Input, InputState}};
    ///
    /// // Both the input and the one-time focus guard belong to this opening.
    /// let input = cx.new(|cx| InputState::new(window, cx).placeholder("URL"));
    /// let initial_focus = Cell::new(true);
    /// window.open_dialog(cx, move |dialog, window, cx| {
    ///     if initial_focus.replace(false) {
    ///         input.focus_handle(cx).focus(window, cx);
    ///     }
    ///     dialog.title("Import").child(Input::new(&input))
    /// });
    /// ```
    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static;

    /// Return true, if there is an active Dialog.
    ///
    /// A dialog that is playing its exit transition is no longer active: it
    /// accepts no input and will unmount when the transition finishes.
    fn has_active_dialog(&mut self, cx: &mut App) -> bool;

    /// Closes the last active Dialog.
    fn close_dialog(&mut self, cx: &mut App);

    /// Identifies the last active Dialog, for [`Self::close_dialog_by_id`]. Right after
    /// [`Self::open_dialog`] that is the new one.
    fn active_dialog_id(&mut self, cx: &mut App) -> Option<usize>;

    /// Closes the Dialog `id` if it is still open, also below other ones.
    fn close_dialog_by_id(&mut self, id: usize, cx: &mut App);

    /// Return the currently focused input state.
    ///
    /// Covers `Input`, `Textarea` and `Editor`, use
    /// [`crate::input::AnyInputState::as_input`] and friends to get the concrete state.
    /// A registration whose focus handle is no longer focused (e.g. the input
    /// was removed from the tree while focused) is treated as `None`.
    #[cfg(any(test, feature = "test-support"))]
    fn focused_input(&mut self, cx: &mut App) -> Option<crate::input::AnyInputState>;
}

impl WindowExt for Window {
    #[inline]
    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    {
        WindowState::update(self, cx, move |root, window, cx| {
            root.open_dialog(build, window, cx)
        })
    }

    #[inline]
    fn has_active_dialog(&mut self, cx: &mut App) -> bool {
        WindowState::read(self, cx)
            .active_dialogs
            .iter()
            .any(|dialog| !dialog.closing)
    }

    #[inline]
    fn close_dialog(&mut self, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.close_dialog(window, cx);
        })
    }

    fn active_dialog_id(&mut self, cx: &mut App) -> Option<usize> {
        WindowState::read(self, cx).newest_dialog_id()
    }

    fn close_dialog_by_id(&mut self, id: usize, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.close_dialog_by_id(id, window, cx);
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    fn focused_input(&mut self, cx: &mut App) -> Option<crate::input::AnyInputState> {
        let state = WindowState::read(self, cx)
            .focused_input
            .as_ref()?
            .upgrade()?;
        state.focus_handle(cx).is_focused(self).then_some(state)
    }
}
