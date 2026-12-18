//! The user's own environment templates (global, shared by every project's Pilot settings).
//!
//! One entity per app, created the first time a Pilot settings form opens: nothing is read
//! before. Changes run one after another on the background executor, in click order, so the
//! newest change always lands last in `templates.json`.

use std::collections::VecDeque;

use creso_pilot::{TemplateOp, UserTemplates};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, Task};

/// Called with the result of one change: the new id for a save-as, or the error text.
pub(crate) type TemplateDone = Box<dyn FnOnce(Result<Option<String>, String>, &mut App)>;

/// The user's templates and their pending changes.
pub(crate) struct PilotTemplates {
    /// `None` until loaded.
    user: Option<UserTemplates>,
    loading: bool,
    /// Why loading failed (shown under the template select).
    pub(crate) load_error: Option<String>,
    ops: VecDeque<(TemplateOp, TemplateDone)>,
    save: Option<Task<()>>,
}

/// Handle of the app's single [`PilotTemplates`].
struct SharedPilotTemplates(Entity<PilotTemplates>);

impl Global for SharedPilotTemplates {}

impl PilotTemplates {
    /// The app's templates entity, created (and loaded in the background) on first use.
    pub(crate) fn shared(cx: &mut App) -> Entity<Self> {
        if let Some(shared) = cx.try_global::<SharedPilotTemplates>() {
            return shared.0.clone();
        }
        let entity = cx.new(|cx| {
            let mut templates = Self {
                user: None,
                loading: false,
                load_error: None,
                ops: VecDeque::new(),
                save: None,
            };
            templates.load(cx);
            templates
        });
        cx.set_global(SharedPilotTemplates(entity.clone()));
        entity
    }

    /// The loaded templates (empty while loading).
    pub(crate) fn user(&self) -> UserTemplates {
        self.user.clone().unwrap_or_default()
    }

    /// `true` until the templates are read.
    pub(crate) const fn is_loading(&self) -> bool {
        self.user.is_none()
    }

    fn load(&mut self, cx: &Context<'_, Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        let task = cx
            .background_executor()
            .spawn(async move { UserTemplates::load(&UserTemplates::default_path()) });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |templates, cx| {
                templates.loading = false;
                // A change saved meanwhile already set the newer list: keep it.
                if templates.user.is_some() {
                    return;
                }
                match loaded {
                    Ok(user) => templates.user = Some(user),
                    Err(err) => {
                        tracing::warn!(%err, "Creso Pilot could not read the templates");
                        templates.user = Some(UserTemplates::default());
                        templates.load_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Queues a change; `done` runs once it is saved (or refused).
    pub(crate) fn edit(&mut self, op: TemplateOp, done: TemplateDone, cx: &Context<'_, Self>) {
        self.ops.push_back((op, done));
        if self.save.is_none() {
            self.save_next(cx);
        }
    }

    /// Runs the oldest queued change; the next one starts when it is done.
    fn save_next(&mut self, cx: &Context<'_, Self>) {
        let Some((op, done)) = self.ops.pop_front() else {
            self.save = None;
            return;
        };
        let task = cx
            .background_executor()
            .spawn(async move { UserTemplates::update(&UserTemplates::default_path(), op) });
        self.save = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let outcome = match result {
                Ok((user, id)) => {
                    let _ = this.update(cx, |templates, cx| {
                        templates.user = Some(user);
                        cx.notify();
                    });
                    Ok(id)
                }
                Err(err) => Err(err.to_string()),
            };
            cx.update(|cx| done(outcome, cx));
            let _ = this.update(cx, |templates, cx| templates.save_next(cx));
        }));
    }
}
