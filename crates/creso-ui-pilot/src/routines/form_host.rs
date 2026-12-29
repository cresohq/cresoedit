//! What the create/edit form needs from the view that shows it: the view of a project on this
//! computer ([`super::view`]) or of one on another computer ([`super::away`]).

use std::path::PathBuf;

use creso_kit::{App, Context, SharedString, Window};

use super::form::RoutineForm;

pub(super) trait FormHost: Sized + 'static {
    /// The project of the routine; its accounts and models are the ones of its computer.
    fn project_path(&self, cx: &App) -> PathBuf;

    fn twelve_hour(&self) -> bool;

    /// Which clock the times are of.
    fn clock_name(&self, cx: &App) -> SharedString;

    /// `false` while the last **Save** is still under way.
    fn can_save(&self) -> bool {
        true
    }

    fn form_mut(&mut self) -> Option<&mut RoutineForm>;

    fn save_form(&mut self, window: &Window, cx: &mut Context<'_, Self>);

    fn close_form(&mut self, cx: &mut Context<'_, Self>);

    /// Edits the open form and redraws.
    fn edit_form(
        &mut self,
        edit: impl FnOnce(&mut RoutineForm, &mut App),
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(form) = self.form_mut() {
            edit(form, cx);
            cx.notify();
        }
    }
}
