//! Views that a session extension fills with data and the host draws (`ui.views`).
//!
//! [`LiveViews`] runs per window and extension. It starts no process until a view becomes
//! visible, sends only the events the package subscribed to, combines them into batches and
//! releases the session as soon as no view is visible. Calls that talk to the process block;
//! run them on a background executor. Everything else is cheap and safe on the UI thread.

mod conditions;
mod events;
mod gate;
mod panel;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use creso_extension_api::ui::{
    self, ActivateParams, Activation, Event, HostAction, RenderParams, Topic, ViewModel, method,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

pub use self::conditions::{
    ActiveFile, Condition, InvalidCondition, MenuTarget, ProjectContext, WindowContext, all_hold,
    parse_all,
};
use self::events::EventQueue;
pub use self::gate::{RefreshDecision, RefreshGate};
use crate::ExtensionError;
use crate::session::{
    CallOptions, RefreshSink, Session, SessionKey, SessionProgram, SessionRegistry,
};

/// Time allowed for one event batch, render or click.
const REQUEST_DEADLINE: Duration = Duration::from_secs(10);

/// Where a view appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewKind {
    /// An item in the status bar.
    Status,
    /// A tree in the sidebar, with its own activity bar button.
    Tree,
    /// A list, detail and form panel in the sidebar, with its own activity bar button.
    Panel,
}

impl ViewKind {
    /// Whether the view fills the sidebar panel instead of the status bar.
    pub const fn is_sidebar(self) -> bool {
        matches!(self, Self::Tree | Self::Panel)
    }
}

/// A `[[views]]` entry of a package manifest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewContribution {
    /// Id local to the package, sent in every request about this view.
    pub id: String,
    /// Where the view appears.
    pub kind: ViewKind,
    /// Name shown before the first render and as the sidebar heading.
    pub title: String,
    /// Conditions that must all hold for the view to appear.
    #[serde(default)]
    pub when: Vec<String>,
}

impl ViewContribution {
    /// Checks the id, title and conditions.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), String> {
        if !creso_extension_api::session::valid_name(&self.id) {
            return Err(format!("invalid view id “{}”", self.id));
        }
        if !ui::valid_text(&self.title, 64) {
            return Err(format!("invalid title for view “{}”", self.id));
        }
        if self.when.len() > 8 {
            return Err(format!("too many conditions for view “{}”", self.id));
        }
        let parsed = conditions::parse_all(&self.when).map_err(|error| error.to_string())?;
        if parsed.iter().any(Condition::menu_only) {
            return Err(format!(
                "“folder” and “selection” only apply to commands (view “{}”)",
                self.id
            ));
        }
        Ok(())
    }
}

/// A validated view with parsed conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewSpec {
    /// Id local to the package.
    pub id: String,
    /// Where the view appears.
    pub kind: ViewKind,
    /// Name shown before the first render.
    pub title: String,
    when: Vec<Condition>,
}

impl ViewSpec {
    /// Whether the view should appear in `context`.
    pub fn applies(&self, context: &WindowContext) -> bool {
        conditions::all_hold(&self.when, context)
    }
}

/// Views of one extension in one window.
#[derive(Debug)]
pub struct LiveViews {
    key: SessionKey,
    program: SessionProgram,
    views: Vec<ViewSpec>,
    topics: HashSet<Topic>,
    registry: Arc<SessionRegistry>,
    state: Mutex<State>,
    /// Keeps "take a batch, send it" atomic, so batches reach the process in order.
    sending: Mutex<()>,
}

#[derive(Debug, Default)]
struct State {
    visible: BTreeSet<String>,
    context: WindowContext,
    queue: EventQueue,
    session: Option<Arc<Session>>,
    sink: Option<RefreshSink>,
}

impl State {
    /// Lets go of the session once no view is visible. Its process may live on for other parts
    /// of the extension, so it still hears that the views are hidden.
    fn release(&mut self) -> Option<Arc<Session>> {
        let session = self.session.take()?;
        match send_batch(&session, &mut self.queue) {
            Ok(Some(call)) => call.detach(),
            Ok(None) => {}
            Err(error) => tracing::debug!(%error, "hidden views were not reported"),
        }
        self.queue.clear();
        Some(session)
    }
}

/// Sends the waiting events without waiting for the answer. `None` when there are none.
fn send_batch(
    session: &Session,
    queue: &mut EventQueue,
) -> Result<Option<crate::session::PendingCall>, ExtensionError> {
    let batch = queue.take();
    if batch.events.is_empty() {
        return Ok(None);
    }
    let params = serde_json::to_value(&batch).map_err(ExtensionError::Request)?;
    let options = CallOptions::within(REQUEST_DEADLINE);
    session.call(method::EVENTS, params, options).map(Some)
}

impl LiveViews {
    /// Prepares the views of `extension_id` for `window`. Starts nothing.
    ///
    /// # Errors
    /// Fails for invalid view contributions.
    pub fn new(
        window: u64,
        extension_id: &str,
        program: SessionProgram,
        contributions: &[ViewContribution],
        topics: &[Topic],
        registry: Arc<SessionRegistry>,
    ) -> Result<Self, ExtensionError> {
        let views = contributions
            .iter()
            .map(|view| {
                view.validate().map_err(ExtensionError::Manifest)?;
                Ok(ViewSpec {
                    id: view.id.clone(),
                    kind: view.kind,
                    title: view.title.clone(),
                    when: conditions::parse_all(&view.when)
                        .map_err(|error| ExtensionError::Manifest(error.to_string()))?,
                })
            })
            .collect::<Result<Vec<_>, ExtensionError>>()?;
        Ok(Self {
            key: SessionKey::package(window, extension_id),
            program,
            views,
            topics: topics.iter().copied().collect(),
            registry,
            state: Mutex::new(State::default()),
            sending: Mutex::new(()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Package id of the extension.
    pub fn extension_id(&self) -> &str {
        &self.key.extension_id
    }

    /// All declared views.
    pub fn views(&self) -> &[ViewSpec] {
        &self.views
    }

    /// Routes refresh requests of future sessions to `sink`.
    pub fn on_refresh(&self, sink: RefreshSink) {
        let mut state = self.state();
        if let Some(session) = &state.session {
            session.on_refresh(sink.clone());
        }
        state.sink = Some(sink);
    }

    /// Whether `view` is visible.
    pub fn is_visible(&self, view: &str) -> bool {
        self.state().visible.contains(view)
    }

    /// Whether any view is visible.
    pub fn any_visible(&self) -> bool {
        !self.state().visible.is_empty()
    }

    /// Shows or hides `view`. Hiding the last view lets go of the session; its process exits
    /// when nothing else uses it. Never blocks. Returns whether anything changed.
    pub fn set_visible(&self, view: &str, visible: bool) -> bool {
        if !self.views.iter().any(|spec| spec.id == view) {
            return false;
        }
        let released = {
            let mut state = self.state();
            let changed = if visible {
                state.visible.insert(view.to_owned())
            } else {
                state.visible.remove(view)
            };
            if !changed {
                return false;
            }
            if state.session.is_some() {
                state
                    .queue
                    .push(Event::visibility(view.to_owned(), visible));
            }
            if state.visible.is_empty() {
                state.release()
            } else {
                None
            }
        };
        // Dropped outside the lock: the last owner closes the process in the background.
        drop(released);
        true
    }

    /// Records the window's context and queues the subscribed changes.
    pub fn update_context(&self, context: &WindowContext) {
        let mut state = self.state();
        if state.context == *context {
            return;
        }
        let queue = state.session.is_some();
        if queue
            && state.context.project != context.project
            && self.topics.contains(&Topic::Project)
        {
            state.queue.push(project_event(context));
        }
        if queue
            && state.context.active_file != context.active_file
            && self.topics.contains(&Topic::ActiveFile)
        {
            state.queue.push(active_file_event(context));
        }
        state.context = context.clone();
    }

    /// Queues a save event when the package subscribed and a session runs.
    pub fn saved(&self, path: &str) {
        if !self.topics.contains(&Topic::Saved) {
            return;
        }
        let mut state = self.state();
        if state.session.is_some() {
            state.queue.push(Event::saved(path.to_owned()));
        }
    }

    /// Whether events wait for [`Self::flush`].
    pub fn has_pending(&self) -> bool {
        !self.state().queue.is_empty()
    }

    /// Sends waiting events. Blocks; starts the session when a view is visible.
    ///
    /// # Errors
    /// Fails when the session cannot start or the extension rejects the batch.
    pub fn flush(&self) -> Result<(), ExtensionError> {
        let Some((session, pending)) = self.send_events()? else {
            return Ok(());
        };
        drop(session);
        pending.map_or(Ok(()), |call| call.wait().map(drop))
    }

    /// Renders `view` after sending waiting events. Blocks.
    ///
    /// # Errors
    /// Fails when no view is visible, the session fails, or the model breaks the limits or does
    /// not match the view's kind.
    pub fn render(&self, view: &str) -> Result<ViewModel, ExtensionError> {
        let kind = self.kind(view)?;
        let model: ViewModel = self.request(method::RENDER, &RenderParams::new(view))?;
        model
            .validate()
            .map_err(|reason| self.invalid(view, reason))?;
        let matches = match model {
            ViewModel::Status { .. } | ViewModel::Hidden => kind == ViewKind::Status,
            ViewModel::Tree { .. } => kind == ViewKind::Tree,
            ViewModel::Panel(_) => kind == ViewKind::Panel,
            _ => false,
        };
        if !matches {
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(model)
    }

    /// Reports a click on `view` or one of its tree items. Blocks.
    ///
    /// # Errors
    /// Fails like [`Self::render`].
    pub fn activate(&self, view: &str, item: Option<&str>) -> Result<Activation, ExtensionError> {
        self.kind(view)?;
        let mut params = ActivateParams::new(view);
        params.item = item.map(str::to_owned);
        let activation: Activation = self.request(method::ACTIVATE, &params)?;
        if !is_click_answer(&activation) {
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(activation)
    }

    /// Releases the session, for example before the extension is reloaded.
    pub fn stop(&self) {
        let released = {
            let mut state = self.state();
            for view in std::mem::take(&mut state.visible) {
                state.queue.push(Event::visibility(view, false));
            }
            state.release()
        };
        drop(released);
    }

    pub(super) fn kind(&self, view: &str) -> Result<ViewKind, ExtensionError> {
        self.views
            .iter()
            .find(|spec| spec.id == view)
            .map(|spec| spec.kind)
            .ok_or_else(|| ExtensionError::Provider("Unknown view".into()))
    }

    /// The error for an answer that breaks the rules of a view. The reason is for the author, so
    /// it goes to the log.
    pub(super) fn invalid(&self, view: &str, reason: &str) -> ExtensionError {
        tracing::warn!(extension = %self.key.extension_id, view, reason, "an extension's view is invalid");
        ExtensionError::InvalidResponse
    }

    pub(super) fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        params: &impl serde::Serialize,
    ) -> Result<T, ExtensionError> {
        let params = serde_json::to_value(params).map_err(ExtensionError::Request)?;
        let (session, events) = self.send_events()?.ok_or(ExtensionError::Stopped)?;
        // Sent right behind the batch; the extension handles requests in order.
        let call = session.call(method, params, CallOptions::within(REQUEST_DEADLINE))?;
        if let Some(events) = events {
            events.wait()?;
        }
        Ok(serde_json::from_value(call.wait()?)?)
    }

    /// Starts the session if needed and sends the waiting batch without waiting for it.
    /// Returns `None` when no view is visible.
    #[expect(
        clippy::type_complexity,
        reason = "private helper with a self-explanatory pair"
    )]
    fn send_events(
        &self,
    ) -> Result<Option<(Arc<Session>, Option<crate::session::PendingCall>)>, ExtensionError> {
        let _sending = self.sending.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(session) = self.session()? else {
            return Ok(None);
        };
        // Sent under the lock, so hiding the views cannot overtake this batch.
        let call = send_batch(&session, &mut self.state().queue)?;
        Ok(Some((session, call)))
    }

    /// The running session, started on first use while a view is visible. A new session first
    /// receives the visible views and the current context.
    fn session(&self) -> Result<Option<Arc<Session>>, ExtensionError> {
        {
            let state = self.state();
            if state.visible.is_empty() {
                return Ok(None);
            }
            if let Some(session) = state
                .session
                .as_ref()
                .filter(|session| session.is_running())
            {
                return Ok(Some(Arc::clone(session)));
            }
        }
        let session = self
            .registry
            .package(&self.key, &self.program, ui::CAPABILITY)?;
        let mut state = self.state();
        // Hidden or stopped meanwhile. After a reload the session may already belong to a newer
        // instance, whose sink must stay.
        if state.visible.is_empty() {
            return Ok(None);
        }
        if let Some(sink) = state.sink.clone() {
            session.on_refresh(sink);
        }
        state.queue.clear();
        let visible: Vec<String> = state.visible.iter().cloned().collect();
        for view in visible {
            state.queue.push(Event::visibility(view, true));
        }
        if self.topics.contains(&Topic::Project) {
            let event = project_event(&state.context);
            state.queue.push(event);
        }
        if self.topics.contains(&Topic::ActiveFile) {
            let event = active_file_event(&state.context);
            state.queue.push(event);
        }
        state.session = Some(Arc::clone(&session));
        Ok(Some(session))
    }
}

/// Whether `activation` may answer a click on a status item or tree row: within the limits, and
/// with no action but opening a web page.
fn is_click_answer(activation: &Activation) -> bool {
    matches!(activation.action, None | Some(HostAction::OpenUrl { .. }))
        && activation.validate().is_ok()
}

fn project_event(context: &WindowContext) -> Event {
    Event::project(
        context.project.as_ref().map(|project| project.root.clone()),
        context
            .project
            .as_ref()
            .is_some_and(|project| project.remote),
    )
}

fn active_file_event(context: &WindowContext) -> Event {
    Event::active_file(
        context.active_file.as_ref().map(|file| file.path.clone()),
        context
            .active_file
            .as_ref()
            .map(|file| file.language.clone()),
    )
}
