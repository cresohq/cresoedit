use creso_agents::LocalSessionId;
use creso_core::prompt_skills::PromptSkillCommand;
use gpui_kit::{Context, Window};

use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// Returns true when the draft was handled locally as a skill command.
    pub(super) fn handle_prompt_skill(
        &mut self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.agents.skill_command_error.take().is_some() {
            cx.notify();
        }
        let input = self.agents.prompt_input.clone();
        let draft = input.read(cx).value();
        if self
            .agents
            .expanded_skill_draft
            .as_ref()
            .is_some_and(|(id, expanded)| *id == local_id && *expanded == draft)
        {
            return false;
        }
        self.agents.expanded_skill_draft = None;
        let (range, command) = match PromptSkillCommand::parse(&draft) {
            Ok(Some(invocation)) => invocation,
            Ok(None) => return false,
            Err(error) => {
                self.agents.skill_command_error = Some(error.to_string());
                cx.notify();
                return true;
            }
        };
        if input.read(cx).tokens().iter().any(|token| {
            let token = token.range();
            token.start < range.end && range.start < token.end
        }) {
            self.agents.skill_command_error =
                Some("Put the skill command on its own line after any attachments.".into());
            cx.notify();
            return true;
        }
        let replacement = match command {
            PromptSkillCommand::Create(_) => String::new(),
            PromptSkillCommand::Insert(name) => {
                let Some(text) = self.config.prompt_skills.get(name) else {
                    self.agents.skill_command_error = Some(format!(
                        "Skill ‘{name}’ was not found. Use /skill create {name} to add it."
                    ));
                    cx.notify();
                    return true;
                };
                text.to_owned()
            }
        };
        self.stop_agent_dictation_for_send(cx);
        input.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(replacement, window, cx);
        });
        match command {
            PromptSkillCommand::Create(name) => self.create_skill_from_chat(name, window, cx),
            PromptSkillCommand::Insert(name) => {
                // A snippet can itself contain a command. An unchanged expansion is a draft.
                self.agents.expanded_skill_draft = Some((local_id, input.read(cx).value()));
                self.set_info(format!("Inserted ‘{name}’. Press Enter to send."));
                self.focus_agent_prompt_input(window, cx);
            }
        }
        cx.notify();
        true
    }
}
