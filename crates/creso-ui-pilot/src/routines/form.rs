//! State of the create/edit form: its inputs and choices, and the routine it saves.

use creso_agents::ProviderId;
use creso_kit::component::input::{InputState, TextareaState};
use creso_kit::{App, AppContext as _, Entity, Window};
use creso_pilot::PilotProvider;
use creso_pilot::routine::calendar::{CivilDate, TimeOfDay, WeekdaySet};
use creso_pilot::routine::schedule::{QuickRepeat, RepeatUnit, Schedule};
use creso_pilot::routine::{Routine, RoutineFolder};
use creso_remote::routine_version;
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use super::form_fields::{CustomValues, EndsChoice, FormFields, build_schedule, validate_text};

/// The form while it is open.
pub(super) struct RoutineForm {
    /// Id of the routine being edited (`None` = a new routine).
    pub(super) editing: Option<String>,
    /// [`routine_version`] of the edited routine as the user last knew it.
    pub(super) version: Option<String>,
    pub(super) name: Entity<InputState>,
    pub(super) prompt: Entity<TextareaState>,
    pub(super) hour: Entity<InputState>,
    pub(super) minute: Entity<InputState>,
    pub(super) every: Entity<InputState>,
    pub(super) month_day: Entity<InputState>,
    pub(super) start: Entity<InputState>,
    pub(super) end_date: Entity<InputState>,
    pub(super) end_runs: Entity<InputState>,
    pub(super) quick: QuickRepeat,
    /// The schedule of the picked quick choice (or of the routine being edited).
    pub(super) quick_schedule: Schedule,
    pub(super) unit: RepeatUnit,
    pub(super) weekdays: WeekdaySet,
    pub(super) ends: EndsChoice,
    pub(super) provider: PilotProvider,
    pub(super) folder: RoutineFolder,
    pub(super) catch_up: bool,
    pub(super) error: Option<String>,
    pub(super) today: CivilDate,
}

/// What the form saves (the view adds id and timestamps).
pub(super) struct FormResult {
    pub(super) name: String,
    pub(super) prompt: String,
    pub(super) schedule: Schedule,
    pub(super) provider: PilotProvider,
    pub(super) folder: RoutineFolder,
    pub(super) catch_up: bool,
}

fn input(
    value: String,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

impl RoutineForm {
    /// A form for `existing`, or for a new routine with `provider` (the current defaults).
    pub(super) fn new(
        existing: Option<&Routine>,
        provider: PilotProvider,
        today: CivilDate,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let schedule = existing.map_or_else(
            || Schedule::quick(QuickRepeat::Weekdays, today, TimeOfDay::default()),
            |routine| routine.schedule.clone(),
        );
        let custom = CustomValues::from_schedule(&schedule);
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 14)
                .localized_placeholder(
                    || tr!("routines.form.what_the_agent_does_on_every"),
                    window,
                    cx,
                )
        });
        if let Some(routine) = existing {
            let text = routine.prompt.clone();
            prompt.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        Self {
            editing: existing.map(|routine| routine.id.clone()),
            version: existing.map(routine_version),
            name: input(
                existing.map_or_else(String::new, |r| r.name.clone()),
                tr!("routines.form.name_e_g_triage_new_issues"),
                window,
                cx,
            ),
            prompt,
            hour: input(format!("{:02}", schedule.time.hour), "HH", window, cx),
            minute: input(format!("{:02}", schedule.time.minute), "MM", window, cx),
            every: input(custom.every, "1", window, cx),
            month_day: input(custom.month_day, "1–31", window, cx),
            start: input(custom.start, "YYYY-MM-DD", window, cx),
            end_date: input(custom.end_date, "YYYY-MM-DD", window, cx),
            end_runs: input(custom.end_runs, "10", window, cx),
            quick: schedule.quick_kind(),
            unit: schedule.unit,
            weekdays: schedule.weekdays(),
            ends: custom.ends,
            quick_schedule: schedule,
            provider: existing.map_or(provider, |routine| routine.provider.clone()),
            folder: existing.map_or(RoutineFolder::Project, |routine| routine.folder),
            catch_up: existing.is_none_or(|routine| routine.catch_up),
            error: None,
            today,
        }
    }

    /// Picks a quick choice. A quick choice starts today; **Custom…** starts from the schedule
    /// shown so far.
    pub(super) fn pick_quick(&mut self, choice: QuickRepeat, window: &mut Window, cx: &mut App) {
        if choice == QuickRepeat::Custom {
            if self.quick != QuickRepeat::Custom {
                self.fill_custom(window, cx);
            }
        } else if choice != self.quick {
            self.quick_schedule = Schedule::quick(choice, self.today, self.quick_schedule.time);
        }
        self.quick = choice;
    }

    /// Copies the quick choice's schedule into the custom fields.
    fn fill_custom(&mut self, window: &mut Window, cx: &mut App) {
        let values = CustomValues::from_schedule(&self.quick_schedule);
        self.unit = self.quick_schedule.unit;
        self.weekdays = self.quick_schedule.weekdays();
        self.ends = values.ends;
        for (state, text) in [
            (&self.every, values.every),
            (&self.month_day, values.month_day),
            (&self.start, values.start),
            (&self.end_date, values.end_date),
            (&self.end_runs, values.end_runs),
        ] {
            state.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// Picks the provider; account and model go back to its defaults.
    pub(super) fn pick_provider(&mut self, provider: ProviderId) {
        if self.provider.provider != provider {
            self.provider = PilotProvider::new(provider);
        }
    }

    /// The routine the form describes, or why it cannot be saved.
    pub(super) fn collect(&self, cx: &App) -> Result<FormResult, String> {
        let (name, prompt) =
            validate_text(&self.name.read(cx).value(), &self.prompt.read(cx).value())?;
        let text = |state: &Entity<InputState>| state.read(cx).value().to_string();
        let (hour, minute, every, month_day) = (
            text(&self.hour),
            text(&self.minute),
            text(&self.every),
            text(&self.month_day),
        );
        let (start, end_date, end_runs) = (
            text(&self.start),
            text(&self.end_date),
            text(&self.end_runs),
        );
        let schedule = build_schedule(&FormFields {
            quick: self.quick,
            quick_schedule: &self.quick_schedule,
            hour: &hour,
            minute: &minute,
            every: &every,
            unit: self.unit,
            weekdays: self.weekdays,
            month_day: &month_day,
            start: &start,
            ends: self.ends,
            end_date: &end_date,
            end_runs: &end_runs,
        })?;
        Ok(FormResult {
            name,
            prompt,
            schedule,
            provider: self.provider.clone(),
            folder: self.folder,
            catch_up: self.catch_up,
        })
    }
}
