use crate::agent_panel::AgentPanelView;
use std::{ops::Range, path::PathBuf};

use creso_agents::ContextAttachment;
use creso_core::prompt_skills::{PromptSkillCommand, PromptSkills};
use gpui_kit::component::{ActiveTheme, input::TextareaState};
use gpui_kit::{
    Context, Div, Entity, InteractiveElement, ParentElement, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::inline_attachments::{inline_token_for_attachment, next_inline_token_id};
use crate::workspace::CresoWorkspace;

#[derive(Default)]
pub(super) struct SkillPicker {
    query: Option<SkillQuery>,
    selected: usize,
    dismissed: bool,
    scroll: ScrollHandle,
}

#[derive(Debug, PartialEq, Eq)]
struct SkillQuery {
    range: Range<usize>,
    prefix: String,
}

impl SkillQuery {
    fn at(draft: &str, selection: Range<usize>) -> Option<Self> {
        if !selection.is_empty() {
            return None;
        }
        let before = draft.get(..selection.start)?;
        let after = draft.get(selection.end..)?;
        let line = before.rsplit('\n').next()?.trim_start();
        let prefix = line.strip_prefix('/')?;
        if !after.split('\n').next()?.trim().is_empty()
            || !prefix
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
        {
            return None;
        }
        Some(Self {
            range: before.len() - line.len()..before.len(),
            prefix: prefix.to_ascii_lowercase(),
        })
    }

    fn matches<'a>(&self, skills: &'a PromptSkills) -> Vec<SkillChoice<'a>> {
        let mut choices: Vec<_> = skills
            .iter()
            .filter(|(name, _)| name.starts_with(&self.prefix))
            .map(|(name, _)| SkillChoice::Insert(name))
            .collect();
        if "create".starts_with(&self.prefix) {
            choices.push(SkillChoice::Create);
        }
        choices
    }
}

enum SkillChoice<'a> {
    Insert(&'a str),
    Create,
}

impl SkillPicker {
    fn options<'a>(&self, skills: &'a PromptSkills) -> Option<(&SkillQuery, Vec<SkillChoice<'a>>)> {
        let query = self.query.as_ref().filter(|_| !self.dismissed)?;
        let choices = query.matches(skills);
        (!choices.is_empty()).then_some((query, choices))
    }
}

impl CresoWorkspace {
    fn expanded_skill_draft_is_current(&self, draft: &str, cx: &Context<'_, Self>) -> bool {
        let active_id = self.active_agent_session_id(cx);
        self.agent_state(cx)
            .expanded_skill_draft
            .as_ref()
            .is_some_and(|(id, expanded)| Some(*id) == active_id && expanded.as_ref() == draft)
    }

    pub(super) fn handle_skill_enter(
        &mut self,
        plain: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.accept_skill_choice(
            self.agent_state(cx).skill_picker.selected,
            plain,
            window,
            cx,
        ) {
            return true;
        }
        let state = self.agent_state(cx).prompt_input.read(cx);
        let draft = state.value();
        if self.agent_state(cx).skill_picker.dismissed
            || self.expanded_skill_draft_is_current(&draft, cx)
        {
            return false;
        }
        match PromptSkillCommand::parse(&draft) {
            Ok(Some((range, command))) if state.selected_range().start >= range.start => {
                self.apply_skill_command(range, command, plain, window, cx)
            }
            Err(error)
                if state.selected_range().start
                    >= draft.trim_end().rfind('\n').map_or(0, |i| i + 1) =>
            {
                self.update_agent_state(cx, |agents| {
                    agents.skill_command_error = Some(error.to_string());
                });
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub(super) fn accept_skill_choice(
        &mut self,
        index: usize,
        plain: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some((query, choices)) = self
            .agent_state(cx)
            .skill_picker
            .options(&self.config.prompt_skills)
        else {
            return false;
        };
        let state = self.agent_state(cx).prompt_input.read(cx);
        if SkillQuery::at(&state.value(), state.selected_range()).as_ref() != Some(query) {
            return false;
        }
        let range = query.range.clone();
        let name = match choices.get(index) {
            Some(SkillChoice::Insert(name)) => (*name).to_owned(),
            Some(SkillChoice::Create) => {
                return self.apply_skill_command(
                    range,
                    PromptSkillCommand::Create(""),
                    plain,
                    window,
                    cx,
                );
            }
            None => return false,
        };
        self.apply_skill_command(range, PromptSkillCommand::Insert(&name), plain, window, cx)
    }

    fn apply_skill_command(
        &mut self,
        range: Range<usize>,
        command: PromptSkillCommand<'_>,
        plain: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(local_id) = self.active_agent_session_id(cx) else {
            return false;
        };
        let input = self.agent_state(cx).prompt_input.clone();
        if input.read(cx).tokens().iter().any(|token| {
            let token = token.range();
            token.start < range.end && range.start < token.end
        }) {
            return false;
        }
        let text = match command {
            PromptSkillCommand::Create(_) => String::new(),
            PromptSkillCommand::Insert(name) => {
                let Some(text) = self.config.prompt_skills.get(name) else {
                    self.update_agent_state(cx, |agents| {
                        agents.skill_command_error = Some(format!("Skill ‘{name}’ was not found."));
                    });
                    cx.notify();
                    return true;
                };
                text.to_owned()
            }
        };
        self.stop_agent_dictation_for_send(cx);
        self.update_agent_state(cx, |agents| agents.skill_command_error = None);
        if let PromptSkillCommand::Insert(name) = command
            && !plain
        {
            let line_count = text.lines().count();
            let unit = if line_count == 1 { "line" } else { "lines" };
            let chip = ContextAttachment {
                label: format!("{name} ({line_count} {unit})"),
                path: PathBuf::new(),
                line_range: None,
                snippet: Some(text),
                image: None,
                prompt_skill: true,
                inline_range: None,
            };
            let id = self.update_agent_state(cx, |agents| {
                next_inline_token_id(&mut agents.inline_attachment_seq)
            });
            let token = inline_token_for_attachment(&id, &chip);
            if input
                .update(cx, |state, cx| {
                    state.replace_range_with_token(range, token, window, cx)
                })
                .is_err()
            {
                self.update_agent_state(cx, |agents| {
                    agents.skill_command_error = Some(format!("Could not insert ‘{name}’."));
                });
                cx.notify();
                return true;
            }
            self.update_agent_state(cx, |agents| agents.inline_attachments.insert(id, chip));
        } else {
            input.update(cx, |state, cx| {
                state.set_selected_range(range, cx);
                state.replace(text, window, cx);
            });
            if matches!(command, PromptSkillCommand::Insert(_)) {
                let expanded_skill_draft = Some((local_id, input.read(cx).value()));
                self.update_agent_state(cx, |agents| {
                    agents.expanded_skill_draft = expanded_skill_draft;
                });
            }
        }
        self.update_agent_state(cx, |agents| agents.skill_picker = SkillPicker::default());
        match command {
            PromptSkillCommand::Create(name) => self.create_skill_from_chat(name, window, cx),
            PromptSkillCommand::Insert(_) => self.focus_agent_prompt_input(window, cx),
        }
        cx.notify();
        true
    }
}

impl AgentPanelView {
    pub(super) fn sync_skill_picker(
        &mut self,
        input: &Entity<TextareaState>,
        cx: &mut Context<'_, Self>,
    ) {
        let input = input.read(cx);
        let draft = input.value();
        let expanded = self
            .state
            .expanded_skill_draft
            .as_ref()
            .is_some_and(|(id, expanded)| {
                Some(*id) == self.active_agent_session_id(cx) && expanded.as_ref() == draft.as_ref()
            });
        let query = if expanded {
            None
        } else {
            SkillQuery::at(&draft, input.selected_range())
        };
        if self.state.skill_picker.query != query {
            self.state.skill_picker = SkillPicker {
                query,
                ..SkillPicker::default()
            };
            cx.notify();
        }
    }

    pub(super) fn move_skill_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let skills = &self.state.config.prompt_skills;
        let picker = &mut self.state.skill_picker;
        if let Some((_, choices)) = picker.options(skills) {
            picker.selected = picker
                .selected
                .saturating_add_signed(delta)
                .min(choices.len() - 1);
            picker.scroll.scroll_to_item(picker.selected);
            cx.stop_propagation();
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    pub(super) fn dismiss_skill_picker(&mut self, cx: &mut Context<'_, Self>) {
        if self
            .state
            .skill_picker
            .options(&self.state.config.prompt_skills)
            .is_some()
        {
            self.state.skill_picker.dismissed = true;
            cx.stop_propagation();
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    pub(super) fn render_skill_picker(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let picker = &self.state.skill_picker;
        let (_, choices) = picker.options(&self.state.config.prompt_skills)?;
        let theme = cx.theme();
        let show_shortcuts = choices
            .iter()
            .any(|choice| matches!(choice, SkillChoice::Insert(_)));
        let list = div()
            .id("agent-skill-picker")
            .track_scroll(&picker.scroll)
            .overflow_y_scroll()
            .max_h(px(144.0))
            .children(choices.into_iter().enumerate().map(|(index, choice)| {
                let (command, description) = match choice {
                    SkillChoice::Insert(name) => (
                        format!("/{name}"),
                        self.state.config.prompt_skills.get(name).and_then(|text| {
                            text.lines().map(str::trim).find(|line| !line.is_empty())
                        }),
                    ),
                    SkillChoice::Create => ("/create".to_owned(), Some("Create skill…")),
                };
                let selected = index == picker.selected;
                let highlight = theme.list_active;
                div()
                    .id(("agent-skill", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .text_sm()
                    .cursor_pointer()
                    .bg(if selected { highlight } else { theme.tab_bar })
                    .hover(move |style| style.bg(highlight))
                    .child(div().max_w(px(180.0)).truncate().child(command))
                    .children(description.map(|description| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(description.to_owned())
                    }))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.accept_skill_choice(index, false, window, cx);
                    }))
            }));
        Some(
            div()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(list)
                .children(show_shortcuts.then(|| {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_3()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .border_t_1()
                        .border_color(theme.border)
                        .child("Enter  Attach skill")
                        .child("Shift+Enter  Insert text")
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{SkillChoice, SkillQuery};
    use creso_core::prompt_skills::{PromptSkillError, PromptSkills};

    #[test]
    fn finds_only_a_standalone_slash_at_the_caret() -> Result<(), &'static str> {
        let before = "Prüfen\n  /Re";
        let draft = format!("{before}  \nKeep this.");
        let query = SkillQuery::at(&draft, before.len()..before.len()).ok_or("missing query")?;
        assert_eq!(query.prefix, "re");
        assert_eq!(draft.get(query.range), Some("/Re"));

        for text in ["Review /src", "/src/file", "/review more"] {
            assert!(SkillQuery::at(text, text.len()..text.len()).is_none());
        }
        assert!(SkillQuery::at("/review", 4..4).is_none());
        assert!(SkillQuery::at("/review", 0..7).is_none());
        assert!(SkillQuery::at("/", 1..1).is_some());
        Ok(())
    }

    #[test]
    fn filters_and_orders_saved_skills_and_exposes_creation() -> Result<(), PromptSkillError> {
        let mut skills = PromptSkills::default();
        skills.save("review-tests", "Check tests".into(), None)?;
        skills.save("review", "Check changes".into(), None)?;
        skills.save("explain", "Explain changes".into(), None)?;
        let names = SkillQuery::at("/RE", 3..3).map(|query| query.matches(&skills));
        assert!(matches!(
            names.as_deref(),
            Some([
                SkillChoice::Insert("review"),
                SkillChoice::Insert("review-tests")
            ])
        ));
        let all =
            SkillQuery::at("/", 1..1).map(|query| query.matches(&PromptSkills::default()).len());
        assert_eq!(all, Some(1));
        Ok(())
    }
}
