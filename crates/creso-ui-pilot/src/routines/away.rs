//! The routines of a project on another computer: the list, the same form as for the routines of
//! this computer, and what that computer answers.

mod list;

use std::path::{Path, PathBuf};

use creso_chats_client::computers::unique_name;
use creso_chats_client::protocol::{Answer, Command};
use creso_core::clock::unix_secs_signed;
use creso_kit::{
    App, Context, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window,
    div,
};
use creso_pilot::PilotProvider;
use creso_pilot::routine::agent_input::schedule_value;
use creso_pilot::routine::calendar::CivilDate;
use creso_remote::{
    CreateRoutineRequest, EditRoutineRequest, RoutineAction, RoutineAnswer, RoutineError,
    RoutineFields, RoutineFormDto,
};
use creso_ui_agents::away::Computers;
use creso_ui_agents::chats;
use creso_ui_shared::render_span;

use super::form::{FormResult, RoutineForm};
use super::form_host::FormHost;
use super::form_render::render_form;
use crate::WindowActions;
use crate::away::{There, open_chat};

pub struct AwayRoutinesView {
    project: PathBuf,
    host: WindowActions,
    form: Option<AwayForm>,
    /// The form of a routine is on its way.
    opening: bool,
    /// The Full Auto warning is open.
    confirming: bool,
    /// The routine whose delete waits for confirmation.
    confirm_delete: Option<String>,
    /// Why the last button did nothing.
    problem: Option<String>,
    /// Times use a 12-hour clock (read when the view opens, not in `render`).
    twelve_hour: bool,
    _observe: Subscription,
}

struct AwayForm {
    form: RoutineForm,
    /// Names the new routine, so that saving again never makes a second one.
    request_id: String,
    /// The user agreed to Full Auto in this project, there or here.
    full_auto: FullAuto,
    saving: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FullAuto {
    Unconfirmed,
    /// The other computer does not know it yet.
    AgreedHere,
    KnownThere,
}

impl std::fmt::Debug for AwayRoutinesView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AwayRoutinesView")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

/// Why the other computer did not do it, in the language of the interface.
fn error_text(error: &RoutineError) -> String {
    let text = match error {
        RoutineError::Off => tr!("computers.routines.off"),
        RoutineError::Loading => tr!("computers.routines.loading"),
        RoutineError::Unreadable => tr!("computers.routines.unreadable"),
        RoutineError::Gone => tr!("computers.routines.gone"),
        RoutineError::Changed => tr!("routines.routines.changed_elsewhere"),
        RoutineError::NeedsConfirmation => {
            tr!("routines.routines.routines_run_agents_in_full_auto")
        }
        RoutineError::NotSaved => tr!("computers.routines.not_saved"),
        RoutineError::Running => tr!("computers.routines.running"),
        RoutineError::Invalid(problem) => creso_i18n::library_text(problem),
    };
    text.to_owned()
}

fn fields(result: FormResult) -> RoutineFields {
    RoutineFields {
        name: result.name,
        prompt: result.prompt,
        schedule: schedule_value(&result.schedule),
        provider: result.provider.provider,
        profile_id: result.provider.profile_id,
        model: result.provider.model,
        thinking: result.provider.thinking,
        folder: result.folder,
        catch_up: result.catch_up,
    }
}
impl AwayRoutinesView {
    pub fn new(project: PathBuf, host: WindowActions, cx: &mut Context<'_, Self>) -> Self {
        Self {
            project,
            host,
            form: None,
            opening: false,
            confirming: false,
            confirm_delete: None,
            problem: None,
            twelve_hour: false,
            _observe: cx.observe_global::<Computers>(|_, cx| cx.notify()),
        }
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    /// Called when the view is shown.
    pub fn opened(&mut self, twelve_hour: bool, cx: &mut Context<'_, Self>) {
        self.twelve_hour = twelve_hour;
        cx.notify();
    }

    /// Asks the other computer. `then` gets what it answered, or why it did not do it.
    fn ask(
        &mut self,
        action: RoutineAction,
        window: &Window,
        cx: &mut Context<'_, Self>,
        then: impl FnOnce(
            &mut Self,
            Result<RoutineAnswer, Refused>,
            &mut Window,
            &mut Context<'_, Self>,
        ) + 'static,
    ) {
        self.problem = None;
        cx.notify();
        let command = Command::Routine {
            project: self.project.clone(),
            action,
        };
        let view = cx.weak_entity();
        let window = window.window_handle();
        chats::ask(command, cx, move |answer, cx| {
            let answer = match answer {
                Ok(Answer::Routine(Ok(answer))) => Ok(answer),
                Ok(Answer::Routine(Err(error))) => Err(Refused::Routine(error)),
                Ok(_) => Ok(RoutineAnswer::Done),
                Err(error) => Err(Refused::Other(error.text())),
            };
            // The view or its window may be closed by now.
            let _ = window.update(cx, |_, window, cx| {
                let _ = view.update(cx, |view, cx| {
                    then(view, answer, window, cx);
                    cx.notify();
                });
            });
        });
    }

    /// Presses a button of a routine, which only answers when it did not work.
    fn press(&mut self, action: RoutineAction, window: &Window, cx: &mut Context<'_, Self>) {
        self.ask(action, window, cx, |view, answer, _, _| {
            if let Err(refused) = answer {
                view.problem = Some(refused.text());
            }
        });
    }

    fn open_form(&mut self, id: Option<String>, window: &Window, cx: &mut Context<'_, Self>) {
        self.opening = true;
        let action = id.map_or(RoutineAction::NewForm, |id| RoutineAction::EditForm { id });
        self.ask(action, window, cx, |view, answer, window, cx| {
            view.opening = false;
            match answer {
                Ok(RoutineAnswer::Form(form)) => view.show_form(*form, window, cx),
                Ok(_) => {}
                Err(refused) => view.problem = Some(refused.text()),
            }
        });
    }

    fn show_form(&mut self, dto: RoutineFormDto, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(today) = CivilDate::parse(&dto.today) else {
            self.problem = Some(error_text(&RoutineError::Loading));
            return;
        };
        let provider = PilotProvider {
            provider: dto.fields.provider,
            profile_id: dto.fields.profile_id.clone(),
            model: dto.fields.model.clone(),
            thinking: dto.fields.thinking.clone(),
            priority: 0,
        };
        let existing = match dto.id {
            Some(id) => match dto.fields.into_routine(id, today, unix_secs_signed()) {
                Ok(routine) => Some(routine),
                Err(error) => {
                    self.problem = Some(error_text(&error));
                    return;
                }
            },
            None => None,
        };
        chats::load_models_at(&self.project, provider.provider, cx);
        let mut form = RoutineForm::new(existing.as_ref(), provider, today, window, cx);
        form.version = dto.version;
        self.form = Some(AwayForm {
            form,
            request_id: unique_name(),
            full_auto: if dto.full_auto_confirmed {
                FullAuto::KnownThere
            } else {
                FullAuto::Unconfirmed
            },
            saving: false,
        });
    }

    /// "I understand" in the Full Auto warning.
    fn confirm_full_auto(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.confirming = false;
        if let Some(form) = &mut self.form {
            form.full_auto = FullAuto::AgreedHere;
        }
        self.save(window, cx);
    }

    fn save(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let Some(open) = self.form.as_mut().filter(|open| !open.saving) else {
            return;
        };
        cx.notify();
        let result = match open.form.collect(cx) {
            Ok(result) => fields(result),
            Err(problem) => {
                open.form.error = Some(problem);
                return;
            }
        };
        let action = if let Some(id) = open.form.editing.clone() {
            RoutineAction::Edit {
                id,
                request: Box::new(EditRoutineRequest {
                    version: open.form.version.clone().unwrap_or_default(),
                    fields: result,
                }),
            }
        } else if open.full_auto == FullAuto::Unconfirmed {
            self.confirming = true;
            return;
        } else {
            RoutineAction::Create(Box::new(CreateRoutineRequest {
                request_id: open.request_id.clone(),
                confirm_full_auto: open.full_auto == FullAuto::AgreedHere,
                fields: result,
            }))
        };
        open.saving = true;
        open.form.error = None;
        let request_id = open.request_id.clone();
        self.ask(action, window, cx, move |view, answer, window, cx| {
            let same = |open: &AwayForm| open.request_id == request_id;
            if view.form.as_ref().is_some_and(same) {
                view.saved(answer, window, cx);
            }
        });
    }

    /// What became of **Save**. After a change elsewhere, saving again does what the user wants.
    fn saved(
        &mut self,
        answer: Result<RoutineAnswer, Refused>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Err(refused) = answer else {
            self.close_form(cx);
            return;
        };
        let Some(open) = &mut self.form else {
            return;
        };
        open.saving = false;
        open.form.error = Some(refused.text());
        match refused {
            Refused::Routine(RoutineError::Changed) if open.form.editing.is_some() => {
                self.read_version(window, cx);
            }
            Refused::Routine(RoutineError::Changed | RoutineError::Gone) => {
                open.form.editing = None;
                open.form.version = None;
                open.request_id = unique_name();
                open.form.error = Some(String::from(tr!("routines.routines.deleted_elsewhere")));
            }
            Refused::Routine(RoutineError::NeedsConfirmation) => {
                open.full_auto = FullAuto::Unconfirmed;
                open.form.error = None;
                self.confirming = true;
            }
            Refused::Routine(_) | Refused::Other(_) => {}
        }
    }

    /// Learns the version that another change made, so that saving again replaces it.
    fn read_version(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let Some(open) = &mut self.form else {
            return;
        };
        let Some(id) = open.form.editing.clone() else {
            return;
        };
        open.saving = true;
        let request_id = open.request_id.clone();
        let action = RoutineAction::EditForm { id };
        self.ask(action, window, cx, move |view, answer, _, _| {
            let open = view.form.as_mut();
            let Some(open) = open.filter(|open| open.request_id == request_id) else {
                return;
            };
            open.saving = false;
            // Without it, saving again is refused again.
            if let Ok(RoutineAnswer::Form(now)) = answer {
                open.form.version = now.version;
            }
        });
    }

    fn open_chat(&mut self, chat_id: String, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.problem = None;
        let host = self.host.clone();
        let failed = |view: &mut Self, reason, cx: &mut Context<'_, Self>| {
            view.problem = Some(reason);
            cx.notify();
        };
        open_chat(&self.project.clone(), chat_id, &host, failed, window, cx);
    }
}

/// Why something was not done.
#[derive(Debug)]
enum Refused {
    Routine(RoutineError),
    Other(String),
}

impl Refused {
    fn text(&self) -> String {
        match self {
            Self::Routine(error) => error_text(error),
            Self::Other(text) => text.clone(),
        }
    }
}

impl FormHost for AwayRoutinesView {
    fn project_path(&self, _: &App) -> PathBuf {
        self.project.clone()
    }

    fn twelve_hour(&self) -> bool {
        self.twelve_hour
    }

    fn clock_name(&self, cx: &App) -> SharedString {
        let name = There::of(&self.project, cx).map_or("", |there| &there.computer.name);
        SharedString::from(tr!("computers.routines.clock", name))
    }

    fn can_save(&self) -> bool {
        self.form.as_ref().is_some_and(|open| !open.saving)
    }

    fn form_mut(&mut self) -> Option<&mut RoutineForm> {
        self.form.as_mut().map(|open| &mut open.form)
    }

    fn save_form(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.save(window, cx);
    }

    fn close_form(&mut self, cx: &mut Context<'_, Self>) {
        self.form = None;
        self.confirming = false;
        cx.notify();
    }
}

impl Render for AwayRoutinesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("AwayRoutinesView");
        let body = if let Some(open) = &self.form {
            // What is typed stays, whatever happens to the connection.
            Some(render_form(self, &open.form, cx))
        } else {
            There::of(&self.project, cx).map(|there| self.render_list(&there, cx))
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .children(body)
            .children(self.confirming.then(|| Self::render_confirm(cx)))
    }
}

#[cfg(test)]
mod tests;
