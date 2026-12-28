//! Schedule picker and planned-message actions.

use std::time::SystemTime;

use creso_agents::LocalSessionId;
use creso_kit::component::input::InputState;
use creso_kit::{AppContext, Context, Window};
use jiff::ZonedDateTime;

use crate::agent_panel::{ScheduleTimePicker, schedule};
use crate::agent_registry::AgentRegistry;
use crate::workspace::CresoWorkspace;

pub(super) fn validate_schedule<T>(
    open: bool,
    resolve: impl FnOnce() -> Option<T>,
) -> Result<Option<T>, ()> {
    if open {
        resolve().map(Some).ok_or(())
    } else {
        Ok(None)
    }
}

#[test]
fn invalid_schedule_stops_before_plan_resolution() {
    assert!(validate_schedule(true, || None::<u64>).is_err());
    assert_eq!(validate_schedule(false, || Some(1)), Ok(None));
    assert_eq!(validate_schedule(true, || Some(1)), Ok(Some(1)));
}

impl CresoWorkspace {
    /// Opens or closes the HH:MM schedule picker above the composer.
    pub(crate) fn toggle_agent_schedule_picker(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.config.planned_messages_enabled {
            return;
        }
        if self.agent_state(cx).schedule_picker.is_some() {
            self.clear_agent_schedule_picker(cx);
            return;
        }
        let (hour, minute) = schedule::default_picker_components(&ZonedDateTime::now());
        let hour_input = cx.new(|cx| InputState::new(window, cx).placeholder("HH"));
        let minute_input = cx.new(|cx| InputState::new(window, cx).placeholder("MM"));
        hour_input.update(cx, |input, cx| {
            input.set_value(schedule::format_component(hour), window, cx);
        });
        minute_input.update(cx, |input, cx| {
            input.set_value(schedule::format_component(minute), window, cx);
        });
        self.update_agent_state(cx, |agents| {
            agents.schedule_picker = Some(ScheduleTimePicker {
                hour_input: hour_input.clone(),
                minute_input,
            });
        });
        hour_input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Clears the schedule picker so the next Enter sends immediately.
    pub(crate) fn clear_agent_schedule_picker(&self, cx: &mut Context<'_, Self>) {
        self.update_agent_state(cx, |agents| agents.schedule_picker = None);
        cx.notify();
    }

    /// ↑/↓ on the hour or minute field.
    pub(crate) fn nudge_agent_schedule_component(
        &self,
        is_hour: bool,
        delta: i8,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(picker) = self.agent_state(cx).schedule_picker.clone() else {
            return;
        };
        let input = if is_hour {
            picker.hour_input
        } else {
            picker.minute_input
        };
        let max = if is_hour { 23 } else { 59 };
        let current = if is_hour {
            schedule::parse_hour(&input.read(cx).value()).unwrap_or(0)
        } else {
            schedule::parse_minute(&input.read(cx).value()).unwrap_or(0)
        };
        let next = schedule::bump_component(current, max, delta);
        input.update(cx, |state, cx| {
            state.set_value(schedule::format_component(next), window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn agent_schedule_send_at(&self, cx: &Context<'_, Self>) -> Option<SystemTime> {
        let picker = self.agent_state(cx).schedule_picker.as_ref()?;
        let hour = schedule::parse_hour(&picker.hour_input.read(cx).value())?;
        let minute = schedule::parse_minute(&picker.minute_input.read(cx).value())?;
        schedule::resolve_send_at(&ZonedDateTime::now(), hour, minute)
    }

    pub(in crate::agent_panel) fn remove_scheduled_prompt(
        &self,
        local_id: LocalSessionId,
        id: u64,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::cancel_scheduled(&cwd, local_id, Some(id), cx);
        cx.notify();
    }

    pub(in crate::agent_panel) fn clear_scheduled_prompts(
        &self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::cancel_scheduled(&cwd, local_id, None, cx);
        cx.notify();
    }

    pub(in crate::agent_panel) fn send_scheduled_prompt_now(
        &self,
        local_id: LocalSessionId,
        id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        if AgentRegistry::send_scheduled_prompt_now(&cwd, local_id, id, cx) {
            self.focus_agent_prompt_input(window, cx);
            cx.notify();
        }
    }
}
