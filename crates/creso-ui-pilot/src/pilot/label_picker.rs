//! Pickup label picker: a popover listing the repository's labels with their open-issue counts,
//! filtered by a text field that also accepts a name not in the list. It opens from the
//! "Pickup label" settings row and from the label chip in the queue header.
//!
//! The labels are fetched in the background each time the picker opens (one `gh` call per 100
//! labels) and kept in [`LabelList`] for the view's lifetime, so a reopened picker shows them
//! right away while the refresh runs. Nothing is fetched while the picker is closed.

use creso_github::RepoLabel;
use creso_pilot::PilotSettings;
use creso_pilot::settings::DEFAULT_PICKUP_LABEL;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AppContext as _, Context, Div, ElementId, Entity, EventEmitter, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div, px,
};

use super::PilotProject;
use super::label_choices::{
    filter_labels, find_label, free_text_choice, is_unknown_label, label_with_count, resolve_typed,
};
use super::view::PilotView;
use super::view_settings::SettingsForm;
use creso_ui_shared::view_helpers::muted;

/// Width of the picker popover.
const PICKER_WIDTH_PX: f32 = 300.0;
/// Height at which the label list starts to scroll.
const LIST_MAX_HEIGHT_PX: f32 = 260.0;
/// Shown for a chosen label that no issue in the repository has (it is not created on GitHub).
pub(super) const UNKNOWN_LABEL_HINT: &str = "No issue in this repository has this label yet.";

/// Where the picker was opened from (decides what a pick changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PickerTarget {
    /// The "Pickup label" row of the settings form: changes the draft.
    Settings,
    /// The label chip in the queue header: saves the setting and reloads the queue.
    Queue,
}

/// The repository's labels, cached for the view's lifetime.
#[derive(Debug, Default)]
pub(crate) struct LabelList {
    /// `None` until the first fetch finished.
    labels: Option<Vec<RepoLabel>>,
    loading: bool,
    error: Option<String>,
}

impl LabelList {
    /// The labels once loaded.
    pub(super) fn labels(&self) -> Option<&[RepoLabel]> {
        self.labels.as_deref()
    }

    /// Open issues with `name`, when the labels are loaded and it exists.
    pub(super) fn count_of(&self, name: &str) -> Option<u64> {
        find_label(self.labels()?, name).map(|label| label.open_issues)
    }

    /// Marks a fetch as running; `false` when one already is.
    fn start(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if self.loading {
            return false;
        }
        self.loading = true;
        cx.notify();
        true
    }

    fn finish(&mut self, result: Result<Vec<RepoLabel>, String>, cx: &mut Context<'_, Self>) {
        self.loading = false;
        match result {
            Ok(labels) => {
                self.labels = Some(labels);
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
        cx.notify();
    }

    fn fail(&mut self, err: &str, cx: &mut Context<'_, Self>) {
        self.loading = false;
        self.error = Some(err.to_owned());
        cx.notify();
    }
}

/// A label was picked (clicked, or typed and confirmed with Enter).
pub(super) struct LabelPicked(pub(super) String);

/// Contents of the picker popover.
pub(crate) struct LabelPicker {
    list: Entity<LabelList>,
    input: Entity<InputState>,
    /// Label set when the picker opened (shown with a check mark).
    current: String,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<LabelPicked> for LabelPicker {}

impl LabelPicker {
    fn new(list: Entity<LabelList>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter or type a label…"));
        let typed = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.pick_typed(cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        let loaded = cx.observe(&list, |_, _, cx| cx.notify());
        Self {
            list,
            input,
            current: String::new(),
            _subscriptions: [typed, loaded],
        }
    }

    /// Prepares an open: empty filter, check mark on `current`, focus in the filter.
    fn reset(&mut self, current: String, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.current = current;
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Enter in the filter: the typed name, in an existing label's spelling when it matches one.
    fn pick_typed(&self, cx: &mut Context<'_, Self>) {
        let typed = self.input.read(cx).value();
        let labels = self.list.read(cx).labels().unwrap_or_default();
        if let Some(label) = resolve_typed(labels, &typed) {
            cx.emit(LabelPicked(label));
        }
    }

    fn row(
        &self,
        id: impl Into<ElementId>,
        name: String,
        text: String,
        detail: Option<String>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let checked = name.eq_ignore_ascii_case(&self.current);
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|style| style.bg(theme.secondary_hover))
            .child(
                div()
                    .w(px(14.0))
                    .children(checked.then(|| Icon::new(LucideIcon::Check).xsmall())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_sm()
                    .truncate()
                    .child(text),
            )
            .children(detail.map(|detail| {
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(detail)
            }))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(LabelPicked(name.clone()))))
    }

    fn note(text: impl Into<SharedString>, cx: &Context<'_, Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
    }
}

impl Render for LabelPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let typed = self.input.read(cx).value();
        let list = self.list.read(cx);
        let labels = list.labels().unwrap_or_default();
        let mut rows = div()
            .id("pilot-label-list")
            .flex()
            .flex_col()
            .max_h(px(LIST_MAX_HEIGHT_PX))
            .overflow_y_scroll();
        if let Some(name) = free_text_choice(labels, &typed) {
            rows = rows.child(
                self.row(
                    "pilot-label-free",
                    name.to_owned(),
                    format!("Use \"{name}\""),
                    list.labels()
                        .is_some()
                        .then(|| String::from("no issue has it yet")),
                    cx,
                ),
            );
        }
        for (index, label) in filter_labels(labels, &typed).into_iter().enumerate() {
            rows = rows.child(self.row(
                ("pilot-label", index),
                label.name.clone(),
                label.name.clone(),
                Some(label.open_issues.to_string()),
                cx,
            ));
        }
        if list.labels().is_none() && list.loading {
            rows = rows.child(Self::note("Loading labels…", cx));
        } else if list.labels().is_some_and(<[RepoLabel]>::is_empty) {
            rows = rows.child(Self::note("This repository has no labels yet.", cx));
        }
        if let Some(err) = list.error.as_ref() {
            rows = rows.child(Self::note(format!("Could not load labels: {err}"), cx));
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(PICKER_WIDTH_PX))
            .child(Input::new(&self.input).small())
            .child(rows)
    }
}

/// The picker of a view, created when it first opens.
pub(crate) struct PickerSlot {
    picker: Entity<LabelPicker>,
    /// Where the open picker belongs (`None` = closed).
    open: Option<PickerTarget>,
    _picked: Subscription,
}

impl PilotView {
    /// "Pickup label" settings control: the picker button, plus a hint when no issue in the
    /// repository has the chosen label.
    pub(super) fn pickup_label_control(&self, form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let list = self.label_list.read(cx);
        let label = form.draft.pickup_label();
        let button = Button::new("pilot-pickup-label-button")
            .xsmall()
            .outline()
            .label(format!(
                "{} ▾",
                label_with_count(label, list.count_of(label))
            ));
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .child(self.label_popover("pilot-pickup-label", PickerTarget::Settings, button, cx))
            .children(is_unknown_label(list.labels(), label).then(|| muted(UNKNOWN_LABEL_HINT, cx)))
    }

    /// Queue header chip: the active pickup label and the queue length; opens the picker.
    pub(super) fn queue_label_chip(
        &self,
        pilot: &PilotProject,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let label = pilot
            .settings
            .as_ref()
            .map_or(DEFAULT_PICKUP_LABEL, PilotSettings::pickup_label);
        let count = (!pilot.queue_loading)
            .then(|| u64::try_from(pilot.queue.len()).ok())
            .flatten();
        let button = Button::new("pilot-queue-label-button")
            .xsmall()
            .outline()
            .label(label_with_count(label, count))
            .tooltip("Pickup label: click to pick another one");
        self.label_popover("pilot-queue-label", PickerTarget::Queue, button, cx)
    }

    /// `true` when the labels are loaded and none is named `label`.
    pub(super) fn is_unknown_pickup_label(&self, label: &str, cx: &Context<'_, Self>) -> bool {
        is_unknown_label(self.label_list.read(cx).labels(), label)
    }

    /// The trigger `button` with the label picker attached to it.
    pub(super) fn label_popover(
        &self,
        id: &'static str,
        target: PickerTarget,
        button: Button,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let slot = self.label_picker.as_ref();
        let open = slot.is_some_and(|slot| slot.open == Some(target));
        let picker = slot.map(|slot| slot.picker.clone());
        let view = cx.weak_entity();
        Popover::new(id)
            .trigger(button)
            .open(open)
            .on_open_change(move |open, window, cx| {
                let open = *open;
                let _ = view.update(cx, |view, cx| {
                    if open {
                        view.open_label_picker(target, window, cx);
                    } else {
                        view.close_label_picker(cx);
                    }
                });
            })
            .content(move |_, _, _| div().children(picker.clone()))
    }

    fn open_label_picker(
        &mut self,
        target: PickerTarget,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let current = match target {
            PickerTarget::Settings => self.form.as_ref().map(|f| f.draft.pickup_label()),
            PickerTarget::Queue => self
                .pilot
                .read(cx)
                .settings
                .as_ref()
                .map(PilotSettings::pickup_label),
        }
        .unwrap_or_default()
        .to_owned();
        let mut slot = if let Some(slot) = self.label_picker.take() {
            slot
        } else {
            let list = self.label_list.clone();
            let picker = cx.new(|cx| LabelPicker::new(list, window, cx));
            let subscription = cx.subscribe(&picker, |view, _, event: &LabelPicked, cx| {
                view.apply_picked_label(event.0.clone(), cx);
            });
            PickerSlot {
                picker,
                open: None,
                _picked: subscription,
            }
        };
        slot.picker
            .update(cx, |picker, cx| picker.reset(current, window, cx));
        slot.open = Some(target);
        self.label_picker = Some(slot);
        self.load_labels(cx);
        cx.notify();
    }

    /// Closes the picker wherever it is open.
    pub(super) fn close_label_picker(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(slot) = self.label_picker.as_mut()
            && slot.open.take().is_some()
        {
            cx.notify();
        }
    }

    /// Fetches the labels in the background (skipped while a fetch runs).
    fn load_labels(&self, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.pilot.read(cx).gh(cx) else {
            self.label_list.update(cx, |list, cx| {
                list.fail("The GitHub CLI (gh) is not ready.", cx);
            });
            return;
        };
        if !self.label_list.update(cx, LabelList::start) {
            return;
        }
        let task = cx
            .background_executor()
            .spawn(async move { gh.repo_labels().map_err(|err| err.to_string()) });
        let list = self.label_list.downgrade();
        cx.spawn(async move |_, cx| {
            let result = task.await;
            let _ = list.update(cx, |list, cx| list.finish(result, cx));
        })
        .detach();
    }

    fn apply_picked_label(&mut self, label: String, cx: &mut Context<'_, Self>) {
        let Some(target) = self.label_picker.as_mut().and_then(|slot| slot.open.take()) else {
            return;
        };
        match target {
            PickerTarget::Settings => self.edit_draft(|form| form.draft.pickup_label = label, cx),
            PickerTarget::Queue => self.pilot.update(cx, |pilot, cx| {
                let changed = pilot
                    .settings
                    .as_ref()
                    .is_none_or(|s| s.pickup_label() != label);
                if changed {
                    pilot.update_settings(|s| s.pickup_label = label, cx);
                    pilot.refresh_queue(cx);
                }
            }),
        }
        cx.notify();
    }
}
