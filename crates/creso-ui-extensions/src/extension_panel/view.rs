//! State and behavior of the extension panel entity.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use creso_extension_api::dialog::{Field, FieldKind};
use creso_extensions::ui::HostAction;
use creso_extensions::ui::panel::{PanelEvent, PanelModel};
use creso_extensions::views::LiveViews;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription,
    UniformListScrollHandle, Window,
};

use super::model::{self, PAGE, PageCache};
use crate::extension_dialogs::{Entry, initial_entry, submit};

/// What the workspace asks the panel to show.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelState {
    Loading,
    Failed(String),
    Ready(Arc<PanelModel>),
}

/// What the panel tells the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// A message for the status bar.
    Message(String),
    /// A request failed.
    Failed(String),
    /// The extension wants its panel rendered again.
    Refresh,
    /// The extension asks the host to do something for the user.
    Host(HostAction),
    /// Escape in an empty search: hand the focus back to the editor.
    Dismiss,
}

impl EventEmitter<Output> for ExtensionPanel {}

pub(super) enum Control {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
    Checked(bool),
    Choice(Option<usize>),
}

pub(super) struct FormState {
    pub(super) fields: Vec<Field>,
    pub(super) controls: Vec<Control>,
    pub(super) errors: Vec<Option<String>>,
}

pub struct ExtensionPanel {
    live: Arc<LiveViews>,
    pub(super) view: String,
    pub(super) title: String,
    pub(super) state: PanelState,
    pub(super) cache: PageCache,
    pub(super) query: String,
    pub(super) search: Entity<InputState>,
    search_placeholder: String,
    /// The row picked by a click or Enter, highlighted until the extension names another.
    pub(super) picked: Option<String>,
    /// The row the arrow keys moved to.
    pub(super) cursor: Option<usize>,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) form: Option<FormState>,
    /// A model arrived whose form and placeholder the next draw applies.
    model_stale: bool,
    pub(super) focus_handle: FocusHandle,
    subscriptions: Vec<Subscription>,
}

impl fmt::Debug for ExtensionPanel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExtensionPanel")
            .field("view", &self.view)
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

impl Focusable for ExtensionPanel {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ExtensionPanel {
    pub fn new(
        live: Arc<LiveViews>,
        view: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe_in(&search, window, Self::on_search);
        Self {
            live,
            view,
            title,
            state: PanelState::Loading,
            cache: PageCache::default(),
            query: String::new(),
            search,
            search_placeholder: String::new(),
            picked: None,
            cursor: None,
            scroll: UniformListScrollHandle::new(),
            form: None,
            model_stale: false,
            focus_handle: cx.focus_handle(),
            subscriptions: vec![subscription],
        }
    }

    /// Takes the newest render result of the view. The form is rebuilt and the rows are fetched
    /// again by the next draw.
    pub fn set_state(&mut self, state: PanelState, cx: &mut Context<'_, Self>) {
        if let PanelState::Ready(model) = &state {
            if self.query.is_empty() {
                self.cache.set_total(model.total);
            }
            self.cache.invalidate();
            self.picked = None;
            self.model_stale = true;
        }
        self.state = state;
        cx.notify();
    }

    /// Builds what needs a window (form fields, placeholder) once per new model. Runs while the
    /// panel itself draws.
    pub(super) fn apply_model(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !std::mem::take(&mut self.model_stale) {
            return;
        }
        let PanelState::Ready(model) = self.state.clone() else {
            return;
        };
        self.sync_form(&model, window, cx);
        let placeholder = model.search.as_deref().unwrap_or_default();
        if placeholder != self.search_placeholder {
            placeholder.clone_into(&mut self.search_placeholder);
            let owned = self.search_placeholder.clone();
            self.search.update(cx, |search, cx| {
                search.set_placeholder(owned, window, cx);
            });
        }
    }

    fn sync_form(&mut self, model: &PanelModel, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(form) = &model.form else {
            self.form = None;
            return;
        };
        if self
            .form
            .as_ref()
            .is_some_and(|current| current.fields == form.fields)
        {
            return;
        }
        let mut subscriptions = Vec::new();
        let controls = form
            .fields
            .iter()
            .map(|field| control(field, &mut subscriptions, window, cx))
            .collect();
        self.subscriptions.truncate(1);
        self.subscriptions.extend(subscriptions);
        self.form = Some(FormState {
            errors: form
                .fields
                .iter()
                .map(|field| field.error.clone())
                .collect(),
            fields: form.fields.clone(),
            controls,
        });
    }

    fn on_search(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match event {
            InputEvent::Change => {
                let query = input.read(cx).value().to_string();
                if query != self.query {
                    self.set_query(query, cx);
                }
            }
            InputEvent::PressEnter { .. } => self.pick_cursor(cx),
            InputEvent::Focus | InputEvent::Blur => {}
        }
        let _ = window;
    }

    fn set_query(&mut self, query: String, cx: &mut Context<'_, Self>) {
        let total = match (&self.state, query.is_empty()) {
            (PanelState::Ready(model), true) => model.total,
            _ => 0,
        };
        self.query = query;
        self.cache.reset(total);
        self.cursor = None;
        self.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    /// Requests the pages around `visible` that are not current. Called while the list draws.
    pub(super) fn fetch(&mut self, visible: Range<usize>, cx: &Context<'_, Self>) {
        // The list draws its first row alone to measure it; that is no scroll position.
        if visible.len() <= 1 && self.cache.total() > 1 {
            return;
        }
        let pages = self.cache.missing(visible);
        let revision = self.cache.revision();
        for page in pages {
            let live = Arc::clone(&self.live);
            let view = self.view.clone();
            let query = self.query.clone();
            cx.spawn(async move |this, cx| {
                let rows = cx
                    .background_executor()
                    .spawn(async move { live.panel_rows(&view, page * PAGE, PAGE, &query) })
                    .await;
                let _ = this.update(cx, |panel, cx| match rows {
                    Ok(rows) => {
                        if panel.cache.insert(page, revision, rows.rows, rows.total) {
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        panel.cache.failed(page, revision);
                        tracing::debug!(%error, page, "panel rows failed");
                    }
                });
            })
            .detach();
        }
    }

    /// Tells the extension what the user did.
    pub(super) fn send(&self, event: PanelEvent, cx: &Context<'_, Self>) {
        let live = Arc::clone(&self.live);
        let view = self.view.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { live.panel_event(&view, event) })
                .await;
            let _ = this.update(cx, |_, cx| match result {
                Ok(activation) => {
                    if let Some(message) = activation.message {
                        cx.emit(Output::Message(message));
                    }
                    if let Some(action) = activation.action {
                        cx.emit(Output::Host(action));
                    }
                    if activation.refresh {
                        cx.emit(Output::Refresh);
                    }
                }
                Err(error) => cx.emit(Output::Failed(error.to_string())),
            });
        })
        .detach();
    }

    /// Picks the row `index`, if its page arrived.
    pub(super) fn pick(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        let Some(id) = self.cache.row(index).map(|row| row.id.clone()) else {
            return;
        };
        self.cursor = Some(index);
        self.picked = Some(id.clone());
        self.send(PanelEvent::Select { row: id }, cx);
        cx.notify();
    }

    pub(super) fn pick_cursor(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(index) = self.cursor {
            self.pick(index, cx);
        }
    }

    pub(super) fn move_cursor(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let next = model::move_cursor(self.cursor, delta, self.cache.total());
        if next != self.cursor {
            self.cursor = next;
            if let Some(index) = next {
                self.scroll
                    .scroll_to_item(index, gpui_kit::ScrollStrategy::Nearest);
            }
            cx.notify();
        }
    }

    /// Escape: clears the search, then hands the focus back.
    pub(super) fn escape(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.query.is_empty() {
            cx.emit(Output::Dismiss);
        } else {
            self.search.update(cx, |input, cx| input.clean(window, cx));
        }
    }

    /// Whether the list, not a form field, has the keyboard.
    pub(super) fn list_has_focus(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.focus_handle.is_focused(window)
            || self
                .search
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
    }

    pub(super) fn set_checked(&mut self, field: usize, checked: bool, cx: &mut Context<'_, Self>) {
        if let Some(Control::Checked(value)) = self
            .form
            .as_mut()
            .and_then(|form| form.controls.get_mut(field))
        {
            *value = checked;
            cx.notify();
        }
    }

    pub(super) fn choose(&mut self, field: usize, option: usize, cx: &mut Context<'_, Self>) {
        if let Some(Control::Choice(value)) = self
            .form
            .as_mut()
            .and_then(|form| form.controls.get_mut(field))
        {
            *value = Some(option);
            cx.notify();
        }
    }

    /// Sends the form, unless a field is wrong.
    pub(super) fn submit_form(&mut self, cx: &mut Context<'_, Self>) {
        let Some(form) = &mut self.form else {
            return;
        };
        let entries: Vec<Entry> = form
            .controls
            .iter()
            .map(|control| match control {
                Control::Line(state) => Entry::Text(state.read(cx).value().to_string()),
                Control::Area(state) => Entry::Text(state.read(cx).value().to_string()),
                Control::Checked(checked) => Entry::Checked(*checked),
                Control::Choice(choice) => Entry::Choice(*choice),
            })
            .collect();
        match submit(&form.fields, &entries) {
            Ok(values) => {
                form.errors = vec![None; form.fields.len()];
                self.send(PanelEvent::Submit { values }, cx);
            }
            Err(errors) => form.errors = errors,
        }
        cx.notify();
    }
}

fn control(
    field: &Field,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<'_, ExtensionPanel>,
) -> Control {
    let entry = initial_entry(field);
    let text = match &entry {
        Entry::Text(text) => text.clone(),
        Entry::Checked(_) | Entry::Choice(_) => String::new(),
    };
    match (&field.kind, entry) {
        (FieldKind::Multiline, _) => Control::Area(cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(3, 8);
            state.set_value(text, window, cx);
            state
        })),
        (FieldKind::Checkbox, Entry::Checked(checked)) => Control::Checked(checked),
        (FieldKind::Choice { .. }, Entry::Choice(choice)) => Control::Choice(choice),
        (kind, _) => {
            let placeholder = match kind {
                FieldKind::Text {
                    placeholder: Some(placeholder),
                } => placeholder.clone(),
                _ => String::new(),
            };
            let state = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(text, window, cx);
                state
            });
            subscriptions.push(cx.subscribe_in(
                &state,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit_form(cx);
                    }
                },
            ));
            Control::Line(state)
        }
    }
}

/// Hooks of the render-count scenarios (`perf_harness`).
#[cfg(feature = "test-support")]
impl ExtensionPanel {
    pub fn perf_has_row(&self, index: usize) -> bool {
        self.cache.row(index).is_some()
    }

    /// Scrolls the list so row `index` is at the top and draws it.
    pub fn perf_scroll(&self, index: usize, cx: &mut Context<'_, Self>) {
        self.scroll
            .scroll_to_item(index, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    pub fn perf_pick(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        self.pick(index, cx);
    }

    /// The heading of the detail section of the newest model.
    pub fn perf_detail_title(&self) -> Option<String> {
        match &self.state {
            PanelState::Ready(model) => model.detail.as_ref()?.title.clone(),
            _ => None,
        }
    }
}
