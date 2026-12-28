//! Pickup label picker: a popover listing the repository's labels with their open-issue counts,
//! filtered by a text field that also accepts a name not in the list. It opens from the
//! "Pickup label" row in Settings → Creso Pilot and from the label chip in the queue header.
//!
//! The labels are fetched in the background each time the picker opens (one `gh` call per 100
//! labels) and kept in [`LabelList`] for the view's lifetime, so a reopened picker shows them
//! right away while the refresh runs. Nothing is fetched while the picker is closed.

use creso_github::RepoLabel;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::Button;
use creso_kit::component::input::{Input, InputEvent, InputState};
use creso_kit::component::popover::Popover;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    App, AppContext as _, Context, Div, ElementId, Entity, EventEmitter, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div, px,
};
use creso_pilot::PilotSettings;
use creso_pilot::settings::DEFAULT_PICKUP_LABEL;
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use super::PilotProject;
use super::label_choices::{
    filter_labels, find_label, free_text_choice, is_unknown_label, label_with_count, resolve_typed,
};
use super::settings_editor::{PilotSettingsEditor, SettingsForm};
use super::view::PilotView;
use creso_ui_shared::actions::DismissModal;
use creso_ui_shared::gh_status::SharedGhStatus;
use creso_ui_shared::view_helpers::muted;

/// Width of the picker popover.
const PICKER_WIDTH_PX: f32 = 300.0;
/// Height at which the label list starts to scroll.
const LIST_MAX_HEIGHT_PX: f32 = 260.0;
/// Shown for a chosen label that no issue in the repository has (it is not created on GitHub).
const UNKNOWN_LABEL_HINT: creso_i18n::Key =
    tr_key!("pilot.label_picker.no_issue_in_this_repository_has");

/// The repository's labels, cached for the view's lifetime.
#[derive(Debug, Default)]
struct LabelList {
    /// `None` until the first fetch finished.
    labels: Option<Vec<RepoLabel>>,
    loading: bool,
    error: Option<String>,
}

impl LabelList {
    /// The labels once loaded.
    fn labels(&self) -> Option<&[RepoLabel]> {
        self.labels.as_deref()
    }

    /// Open issues with `name`, when the labels are loaded and it exists.
    fn count_of(&self, name: &str) -> Option<u64> {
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
}

/// A label was picked (clicked, or typed and confirmed with Enter).
pub(super) struct LabelPicked(pub(super) String);

/// Contents of the picker popover.
struct LabelPicker {
    list: Entity<LabelList>,
    input: Entity<InputState>,
    /// Label set when the picker opened (shown with a check mark).
    current: String,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<LabelPicked> for LabelPicker {}

impl LabelPicker {
    fn new(list: Entity<LabelList>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("pilot.label_picker.filter_or_type_a_label"),
                window,
                cx,
            )
        });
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
                    tr!("pilot.label_picker.use", name),
                    list.labels()
                        .is_some()
                        .then(|| String::from(tr!("pilot.label_picker.no_issue_has_it_yet"))),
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
            rows = rows.child(Self::note(tr!("pilot.label_picker.loading_labels"), cx));
        } else if list.labels().is_some_and(<[RepoLabel]>::is_empty) {
            rows = rows.child(Self::note(
                tr!("pilot.label_picker.this_repository_has_no_labels_yet"),
                cx,
            ));
        }
        if let Some(err) = list.error.as_ref() {
            rows = rows.child(Self::note(
                tr!("pilot.label_picker.could_not_load_labels", err),
                cx,
            ));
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

/// The label picker of one view: the fetched labels and the popover, created when it first
/// opens. Emits [`LabelPicked`]; the view decides what a pick changes.
pub(crate) struct LabelMenu {
    pilot: Entity<PilotProject>,
    list: Entity<LabelList>,
    picker: Option<(Entity<LabelPicker>, Subscription)>,
    open: bool,
    _loaded: Subscription,
}

impl EventEmitter<LabelPicked> for LabelMenu {}

impl LabelMenu {
    pub(super) fn new(pilot: Entity<PilotProject>, cx: &mut Context<'_, Self>) -> Self {
        let list = cx.new(|_| LabelList::default());
        let loaded = cx.observe(&list, |_, _, cx| cx.notify());
        Self {
            pilot,
            list,
            picker: None,
            open: false,
            _loaded: loaded,
        }
    }

    /// `true` when the labels are loaded and none is named `label`.
    pub(super) fn is_unknown(&self, label: &str, cx: &App) -> bool {
        is_unknown_label(self.list.read(cx).labels(), label)
    }

    /// The trigger `button` with the picker attached to it; `current` gets the check mark.
    fn popover(
        menu: &Entity<Self>,
        id: &'static str,
        current: String,
        button: Button,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let this = menu.read(cx);
        let picker = this.picker.as_ref().map(|(picker, _)| picker.clone());
        let open = this.open;
        let menu = menu.downgrade();
        let menu_on_escape = menu.clone();
        Popover::new(id)
            .trigger(button)
            .open(open)
            .on_open_change(move |open, window, cx| {
                let open = *open;
                let _ = menu.update(cx, |menu, cx| {
                    if open {
                        menu.show(current.clone(), window, cx);
                    } else {
                        menu.close(cx);
                    }
                });
            })
            .content(move |_, _, _| {
                let menu = menu_on_escape.clone();
                // The app binds `escape` to `DismissModal`, which would close Settings.
                div()
                    .capture_action(move |_: &DismissModal, _, cx| {
                        cx.stop_propagation();
                        let _ = menu.update(cx, Self::close);
                    })
                    .children(picker.clone())
            })
    }

    fn show(&mut self, current: String, window: &mut Window, cx: &mut Context<'_, Self>) {
        let picker = if let Some((picker, _)) = &self.picker {
            picker.clone()
        } else {
            let list = self.list.clone();
            let picker = cx.new(|cx| LabelPicker::new(list, window, cx));
            let subscription = cx.subscribe(&picker, |menu, _, picked: &LabelPicked, cx| {
                if std::mem::take(&mut menu.open) {
                    cx.emit(LabelPicked(picked.0.clone()));
                    cx.notify();
                }
            });
            self.picker = Some((picker.clone(), subscription));
            picker
        };
        picker.update(cx, |picker, cx| picker.reset(current, window, cx));
        self.open = true;
        self.load(cx);
        cx.notify();
    }

    pub(super) fn close(&mut self, cx: &mut Context<'_, Self>) {
        if std::mem::take(&mut self.open) {
            cx.notify();
        }
    }

    /// Fetches the labels in the background (skipped while a fetch runs), after checking `gh`
    /// when it was not ready the last time.
    fn load(&self, cx: &mut Context<'_, Self>) {
        if !self.list.update(cx, LabelList::start) {
            return;
        }
        let ready = self.pilot.read(cx).gh(cx);
        let checked = ready.is_none().then(|| SharedGhStatus::refresh(cx));
        let pilot = self.pilot.downgrade();
        let list = self.list.downgrade();
        cx.spawn(async move |_, cx| {
            let gh = if let Some(checked) = checked {
                checked.await;
                pilot.update(cx, |pilot, cx| pilot.gh(cx)).ok().flatten()
            } else {
                ready
            };
            let result = match gh {
                Some(gh) => {
                    cx.background_executor()
                        .spawn(async move { gh.repo_labels().map_err(|err| err.to_string()) })
                        .await
                }
                None => Err(String::from(tr!("pilot.shared.the_github_cli_gh_is_not"))),
            };
            let _ = list.update(cx, |list, cx| list.finish(result, cx));
        })
        .detach();
    }
}

impl PilotSettingsEditor {
    /// "Pickup label" settings control: the picker button, plus a hint when no issue in the
    /// repository has the chosen label.
    pub(super) fn pickup_label_control(&self, form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let labels = self.labels.read(cx);
        let label = form.draft.pickup_label();
        let button = Button::new("pilot-pickup-label-button")
            .debug_selector(|| String::from("pilot-pickup-label-button"))
            .xsmall()
            .outline()
            .label(format!(
                "{} ▾",
                label_with_count(label, labels.list.read(cx).count_of(label))
            ));
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .child(LabelMenu::popover(
                &self.labels,
                "pilot-pickup-label",
                label.to_owned(),
                button,
                cx,
            ))
            .children(
                labels
                    .is_unknown(label, cx)
                    .then(|| muted(UNKNOWN_LABEL_HINT.text(), cx)),
            )
    }
}

impl PilotView {
    /// Queue header chip: the active pickup label and the queue length; opens the picker.
    pub(super) fn queue_label_chip(
        &self,
        pilot: &PilotProject,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement + use<> {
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
            .tooltip(tr!("pilot.label_picker.pickup_label_click_to_pick_another"));
        LabelMenu::popover(
            &self.labels,
            "pilot-queue-label",
            label.to_owned(),
            button,
            cx,
        )
    }

    /// A label picked in the queue header is saved right away and reloads the queue.
    pub(super) fn apply_picked_label(&self, label: String, cx: &mut Context<'_, Self>) {
        self.pilot.update(cx, |pilot, cx| {
            let changed = pilot
                .settings
                .as_ref()
                .is_none_or(|s| s.pickup_label() != label);
            if changed {
                pilot.update_settings(|s| s.pickup_label = label, cx);
                pilot.refresh_queue(cx);
            }
        });
    }
}
